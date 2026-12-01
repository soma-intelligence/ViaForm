//! Catch parameters from the simulator's trained policy (docs/handkit/sim/train/policy.json),
//! turned into the POSES and CATCH frames the simulator's software-in-the-loop sends
//! (handkit/sim/src/catch.rs `hand_poses`, handkit/sim/src/sil.rs). Without the file the
//! fw-core default poses are used.
//!
//! No JSON crate: the file is read for `"name": number` pairs only.

use handkit_fw_core::{CLOSE_DEG, N_JOINTS, PRESHAPE_DEG, max_close_speed};

const DEG: f32 = core::f32::consts::PI / 180.0;

/// Default policy file, relative to this crate.
pub const DEFAULT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/handkit/sim/train/policy.json");

/// Scripted values of the catch parameters (catch.rs `PARAMS`), used when the file lacks one.
const SCRIPTED: [(&str, f64); 7] = [
    ("preshape", 0.35),
    ("close_speed", 1.0),
    ("strength", 1.0),
    ("wrist_flex_rad", 0.0),
    ("thumb_abd_rad", 0.9),
    ("wrist_soft", 0.3),
    ("soft_time_s", 0.15),
];

#[derive(Clone, Debug)]
pub struct CatchPlan {
    /// Where the numbers came from (file path, or "fw-core defaults").
    pub source: String,
    pub preshape: [f32; N_JOINTS],
    pub close: [f32; N_JOINTS],
    /// Closure speed and grip strength, fractions (CATCH speed_q8, strength_q8).
    pub speed: f32,
    pub strength: f32,
    /// Wrist torque fraction during the soft window and its length, seconds.
    pub wrist_soft: f32,
    pub soft_time_s: f32,
    /// Parameters the file did not carry (scripted value used).
    pub missing: Vec<&'static str>,
}

/// The number after `"key":` in `text`.
pub fn json_number(text: &str, key: &str) -> Option<f64> {
    let pat = format!("\"{key}\"");
    let mut from = 0;
    while let Some(k) = text[from..].find(&pat) {
        let mut rest = text[from + k + pat.len()..].trim_start();
        from += k + pat.len();
        if let Some(r) = rest.strip_prefix(':') {
            rest = r.trim_start();
            let end = rest.find(|c: char| !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'))).unwrap_or(rest.len());
            if let Ok(v) = rest[..end].parse::<f64>() {
                return Some(v);
            }
        }
    }
    None
}

fn deg(d: &[f32; N_JOINTS]) -> [f32; N_JOINTS] {
    std::array::from_fn(|j| d[j] * DEG)
}

impl CatchPlan {
    /// fw-core's default poses, the fastest speed the MCPs can follow, full strength, no wrist
    /// softening.
    pub fn defaults() -> Self {
        let preshape = deg(&PRESHAPE_DEG);
        let close = deg(&CLOSE_DEG);
        Self { source: "fw-core defaults".into(), speed: max_close_speed(&preshape, &close), strength: 1.0, wrist_soft: 1.0, soft_time_s: 0.0, preshape, close, missing: vec![] }
    }

    pub fn from_json(text: &str, source: &str) -> Self {
        let mut missing = Vec::new();
        let mut get = |k: &'static str| {
            json_number(text, k).unwrap_or_else(|| {
                missing.push(k);
                SCRIPTED.iter().find(|p| p.0 == k).map(|p| p.1).unwrap_or(0.0)
            }) as f32
        };
        let s = get("preshape");
        let speed = get("close_speed");
        let strength = get("strength");
        let wf = get("wrist_flex_rad");
        let ta = get("thumb_abd_rad");
        let wrist_soft = get("wrist_soft");
        let soft_time_s = get("soft_time_s");
        // catch.rs hand_poses, joint order of fw-core.
        let mut open = [0.0f32; N_JOINTS];
        let mut close = [0.0f32; N_JOINTS];
        for f in 0..4 {
            let b = 2 + 4 * f;
            open[b + 1] = 10.0 * DEG;
            open[b + 2] = 10.0 * DEG;
            close[b + 1] = 80.0 * DEG;
            close[b + 2] = 95.0 * DEG;
        }
        open[18] = 10.0 * DEG;
        open[19] = ta;
        open[20] = 10.0 * DEG;
        open[21] = 10.0 * DEG;
        close[18] = 45.0 * DEG;
        close[19] = (ta + 0.1).min(68.0 * DEG);
        close[20] = 50.0 * DEG;
        close[21] = 60.0 * DEG;
        open[0] = wf;
        close[0] = wf;
        let mut pre = [0.0f32; N_JOINTS];
        for j in 0..N_JOINTS {
            pre[j] = open[j] + (close[j] - open[j]) * s;
        }
        for f in 0..4 {
            let b = 2 + 4 * f;
            pre[b + 3] = 0.75 * pre[b + 2];
            close[b + 3] = 0.75 * close[b + 2];
        }
        Self { source: source.into(), preshape: pre, close, speed: speed.clamp(0.0, 1.0), strength: strength.clamp(0.0, 1.0), wrist_soft: wrist_soft.clamp(0.0, 1.0), soft_time_s: soft_time_s.max(0.0), missing }
    }

    /// Reads `path`; `None` when the file is absent.
    pub fn load(path: &str) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        Some(Self::from_json(&text, path))
    }

    /// The fastest speed whose ramp the MCPs can follow (fw-core `max_close_speed`).
    pub fn speed_limit(&self) -> f32 {
        max_close_speed(&self.preshape, &self.close)
    }
}

pub fn q8(x: f32) -> u8 {
    (x * 255.0).round().clamp(0.0, 255.0) as u8
}

pub fn mrad(q: &[f32; N_JOINTS]) -> [i16; N_JOINTS] {
    std::array::from_fn(|j| (q[j] * 1000.0).round().clamp(-32768.0, 32767.0) as i16)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{ "params": { "close_speed": 0.93, "preshape": 0.25, "strength": 0.96,
        "thumb_abd_rad": 1.117, "wrist_flex_rad": -0.2646 }, "x": [1, 2] }"#;

    #[test]
    fn parses_numbers() {
        assert_eq!(json_number(SAMPLE, "close_speed"), Some(0.93));
        assert_eq!(json_number(SAMPLE, "wrist_flex_rad"), Some(-0.2646));
        assert_eq!(json_number(SAMPLE, "nope"), None);
        assert_eq!(json_number(r#"{"a": 1e-3}"#, "a"), Some(0.001));
    }

    #[test]
    fn poses_follow_catch_rs() {
        let p = CatchPlan::from_json(SAMPLE, "t");
        assert_eq!(p.missing, vec!["wrist_soft", "soft_time_s"]);
        assert!((p.wrist_soft - 0.3).abs() < 1e-6 && (p.soft_time_s - 0.15).abs() < 1e-6);
        assert!((p.close[0] + 0.2646).abs() < 1e-6 && (p.preshape[0] + 0.2646).abs() < 1e-6);
        // Index MCP: 10 deg + (80 - 10) x 0.25 = 27.5 deg; DIP = 0.75 PIP.
        assert!((p.preshape[3] / DEG - 27.5).abs() < 1e-3);
        assert!((p.preshape[5] - 0.75 * p.preshape[4]).abs() < 1e-6);
        assert!((p.close[19] - (1.117f32 + 0.1).min(68.0 * DEG)).abs() < 1e-6);
        assert!(p.speed_limit() > 0.0 && p.speed_limit() <= 1.0);
    }

    #[test]
    fn repo_policy_loads_when_present() {
        if let Some(p) = CatchPlan::load(DEFAULT_PATH) {
            assert!(p.speed > 0.0 && p.strength > 0.0);
        }
        let d = CatchPlan::defaults();
        assert!(d.speed > 0.4 && d.speed < 0.6, "55 deg MCP travel: {}", d.speed);
    }
}
