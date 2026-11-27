//! Mechanism description (JSON): rigid bodies, joints, motors with imposed motion laws. SI
//! units (m, kg, s, rad). Poses are given in the assembled configuration at `t = 0`; joint
//! points and axes are world coordinates in that configuration.

use serde::{Deserialize, Serialize};

pub const GROUND: &str = "ground";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodySpec {
    pub name: String,
    /// kg.
    pub mass: f64,
    /// Inertia about the centre of mass in the body frame, kg m²: `[ixx, iyy, izz]` or
    /// `[ixx, iyy, izz, ixy, iyz, izx]`.
    pub inertia: Vec<f64>,
    /// Centre of mass, world, m.
    pub position: [f64; 3],
    /// Body frame orientation, quaternion `[w, x, y, z]` (default identity).
    #[serde(default)]
    pub orientation: Option<[f64; 4]>,
    /// Initial velocity of the centre of mass, m/s (projected onto the joints).
    #[serde(default)]
    pub velocity: [f64; 3],
    /// Initial angular velocity, world, rad/s.
    #[serde(default)]
    pub angular_velocity: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointKind {
    /// Pivot: shared point, shared axis (1 rotation free).
    Revolute,
    /// Slide: no relative rotation, motion along the axis only (1 translation free).
    Prismatic,
    /// Ball: shared point (3 rotations free).
    Spherical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: JointKind,
    /// Body names, or `ground`.
    pub body_a: String,
    pub body_b: String,
    /// Joint point, world, at t = 0, m.
    pub point: [f64; 3],
    /// Joint axis, world, at t = 0 (revolute and prismatic).
    #[serde(default)]
    pub axis: Option<[f64; 3]>,
}

/// An imposed value over time: angle (rad) of a revolute or travel (m) of a prismatic joint,
/// measured from the assembled configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Law {
    /// `v t`.
    ConstantVelocity { velocity: f64 },
    /// `Σ c_k t^k`.
    Polynomial { coeffs: Vec<f64> },
    /// `offset + amplitude sin(2π f t + phase)`.
    Sine {
        amplitude: f64,
        frequency_hz: f64,
        #[serde(default)]
        phase: f64,
        #[serde(default)]
        offset: f64,
    },
    /// Cubic Hermite through the points (Catmull-Rom slopes), held flat outside.
    Table { t: Vec<f64>, value: Vec<f64> },
}

impl Law {
    pub fn check(&self) -> Result<(), String> {
        match self {
            Law::Table { t, value } => {
                if t.len() < 2 || t.len() != value.len() {
                    return Err("table law: need matching t and value, at least 2 points".into());
                }
                if t.windows(2).any(|w| w[1] <= w[0]) {
                    return Err("table law: t must increase".into());
                }
                Ok(())
            }
            Law::Polynomial { coeffs } if coeffs.is_empty() => Err("polynomial law: no coefficient".into()),
            _ => Ok(()),
        }
    }

    /// Value, first and second derivatives at `t`.
    pub fn eval(&self, t: f64) -> (f64, f64, f64) {
        match self {
            Law::ConstantVelocity { velocity } => (velocity * t, *velocity, 0.0),
            Law::Polynomial { coeffs } => {
                let (mut f, mut d, mut dd) = (0.0, 0.0, 0.0);
                for (k, c) in coeffs.iter().enumerate() {
                    let k = k as i32;
                    f += c * t.powi(k);
                    if k >= 1 {
                        d += c * k as f64 * t.powi(k - 1);
                    }
                    if k >= 2 {
                        dd += c * (k * (k - 1)) as f64 * t.powi(k - 2);
                    }
                }
                (f, d, dd)
            }
            Law::Sine { amplitude, frequency_hz, phase, offset } => {
                let w = 2.0 * std::f64::consts::PI * frequency_hz;
                let a = w * t + phase;
                (offset + amplitude * a.sin(), amplitude * w * a.cos(), -amplitude * w * w * a.sin())
            }
            Law::Table { t: ts, value } => {
                let n = ts.len();
                if t <= ts[0] {
                    return (value[0], 0.0, 0.0);
                }
                if t >= ts[n - 1] {
                    return (value[n - 1], 0.0, 0.0);
                }
                let i = ts.partition_point(|&x| x <= t) - 1;
                let slope = |k: usize| -> f64 {
                    if k == 0 || k == n - 1 {
                        0.0
                    } else {
                        (value[k + 1] - value[k - 1]) / (ts[k + 1] - ts[k - 1])
                    }
                };
                let h = ts[i + 1] - ts[i];
                let s = (t - ts[i]) / h;
                let (p0, p1, m0, m1) = (value[i], value[i + 1], slope(i) * h, slope(i + 1) * h);
                let f = (2.0 * s.powi(3) - 3.0 * s * s + 1.0) * p0 + (s.powi(3) - 2.0 * s * s + s) * m0 + (-2.0 * s.powi(3) + 3.0 * s * s) * p1 + (s.powi(3) - s * s) * m1;
                let d = (6.0 * s * s - 6.0 * s) * p0 + (3.0 * s * s - 4.0 * s + 1.0) * m0 + (-6.0 * s * s + 6.0 * s) * p1 + (3.0 * s * s - 2.0 * s) * m1;
                let dd = (12.0 * s - 6.0) * p0 + (6.0 * s - 4.0) * m0 + (-12.0 * s + 6.0) * p1 + (6.0 * s - 2.0) * m1;
                (f, d / h, dd / (h * h))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotorSpec {
    pub name: String,
    /// The revolute or prismatic joint it drives.
    pub joint: String,
    pub law: Law,
}

fn g_default() -> [f64; 3] {
    [0.0, 0.0, -9.81]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mechanism {
    #[serde(default)]
    pub name: String,
    #[serde(default = "g_default")]
    pub gravity: [f64; 3],
    pub bodies: Vec<BodySpec>,
    pub joints: Vec<JointSpec>,
    #[serde(default)]
    pub motors: Vec<MotorSpec>,
}

fn d_dt() -> f64 {
    1.0e-3
}
fn d_every() -> usize {
    1
}
fn d_baum() -> f64 {
    20.0
}
fn d_tol() -> f64 {
    1.0e-10
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionOptions {
    /// End time, s.
    pub t_end: f64,
    /// Time step, s.
    #[serde(default = "d_dt")]
    pub dt: f64,
    /// Record every n steps.
    #[serde(default = "d_every")]
    pub record_every: usize,
    /// Baumgarte damping `α` and stiffness `β` (1/s): `Φ'' + 2αΦ' + β²Φ = 0`.
    #[serde(default = "d_baum")]
    pub alpha: f64,
    #[serde(default = "d_baum")]
    pub beta: f64,
    /// Newton tolerance on the trapezoidal step (relative).
    #[serde(default = "d_tol")]
    pub tol: f64,
}

impl Default for MotionOptions {
    fn default() -> Self {
        MotionOptions { t_end: 1.0, dt: d_dt(), record_every: d_every(), alpha: d_baum(), beta: d_baum(), tol: d_tol() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_law_derivatives() {
        let law = Law::Table { t: vec![0.0, 1.0, 2.0, 3.0], value: vec![0.0, 1.0, 4.0, 9.0] };
        let h = 1e-5;
        for &t in &[0.3, 1.5, 2.2] {
            let (f0, d0, dd0) = law.eval(t);
            let (fp, dp, _) = law.eval(t + h);
            let (fm, dm, _) = law.eval(t - h);
            assert!(((fp - fm) / (2.0 * h) - d0).abs() < 1e-6);
            assert!(((dp - dm) / (2.0 * h) - dd0).abs() < 1e-4);
            assert!(f0.is_finite());
        }
        assert_eq!(law.eval(1.0).0, 1.0);
    }
}
