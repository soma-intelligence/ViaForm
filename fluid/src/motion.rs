//! Prescribed rigid-body motion for moving walls (VF-49).
//!
//! A [`Body`] is any geometry that answers an inside test and a ray hit ([`BodyGeometry`]:
//! the shape primitives, unions of them, the mesh variant, or a closure) plus a [`Motion`].
//! The solver ([`crate::Solver::add_body`]) re-voxelizes each body every step through the inverse
//! of its pose and applies moving-wall interpolated bounce-back with the local wall velocity.
//!
//! Frames and units. Everything here is in lattice units: positions in cells (cell `(i, j, k)`
//! has its centre at the integer point `(i, j, k)`), time in steps, velocities in cells per step,
//! angular velocities in radians per step. The body frame is the lattice frame at the motion's
//! reference pose (time 0 for [`Motion::Steady`], zero angle and displacement for a schedule).
//! A geometry in its own units (millimetres, say) is mapped with [`Body::on_grid`].
//!
//! A pose maps a body point `b` to the world point `x = R (b - c) + p`, where `c` is the motion's
//! reference point in the body frame and `p` its world position. The velocity of the world point
//! `x` of the body is `v + omega x (x - p)`.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::EngineError;
use crate::geometry::Shape;

/// 3 by 3 matrix, row major.
pub type Mat3 = [[f64; 3]; 3];

const IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn mat_vec(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn mat_t_vec(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
        m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
        m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
    ]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if n > 0.0 && n.is_finite() {
        [a[0] / n, a[1] / n, a[2] / n]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Rotation by `angle` radians about the unit axis `a` (Rodrigues' formula).
pub fn rotation(a: [f64; 3], angle: f64) -> Mat3 {
    let (s, c) = angle.sin_cos();
    let k = 1.0 - c;
    let [x, y, z] = a;
    [
        [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
        [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
        [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
    ]
}

/// Pose and velocity of a rigid body at one instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigidState {
    /// Body-to-world rotation.
    pub rotation: Mat3,
    /// Reference point in the body frame (the pivot).
    pub reference: [f64; 3],
    /// World position of the reference point.
    pub position: [f64; 3],
    /// Angular velocity, world frame, radians per step.
    pub omega: [f64; 3],
    /// Velocity of the reference point, cells per step.
    pub velocity: [f64; 3],
}

impl RigidState {
    /// At rest at the reference pose.
    pub fn identity() -> RigidState {
        RigidState {
            rotation: IDENTITY,
            reference: [0.0; 3],
            position: [0.0; 3],
            omega: [0.0; 3],
            velocity: [0.0; 3],
        }
    }

    /// World point of the body point `b`.
    pub fn to_world(&self, b: [f64; 3]) -> [f64; 3] {
        let d = [
            b[0] - self.reference[0],
            b[1] - self.reference[1],
            b[2] - self.reference[2],
        ];
        let r = mat_vec(&self.rotation, d);
        [
            r[0] + self.position[0],
            r[1] + self.position[1],
            r[2] + self.position[2],
        ]
    }

    /// Body point of the world point `x` (inverse transform).
    pub fn to_body(&self, x: [f64; 3]) -> [f64; 3] {
        let d = [
            x[0] - self.position[0],
            x[1] - self.position[1],
            x[2] - self.position[2],
        ];
        let r = mat_t_vec(&self.rotation, d);
        [
            r[0] + self.reference[0],
            r[1] + self.reference[1],
            r[2] + self.reference[2],
        ]
    }

    /// A world direction expressed in the body frame.
    pub fn direction_to_body(&self, d: [f64; 3]) -> [f64; 3] {
        mat_t_vec(&self.rotation, d)
    }

    /// A body direction expressed in the world frame.
    pub fn direction_to_world(&self, d: [f64; 3]) -> [f64; 3] {
        mat_vec(&self.rotation, d)
    }

    /// Velocity of the body material at the world point `x`: `v + omega x (x - p)`.
    pub fn velocity_at(&self, x: [f64; 3]) -> [f64; 3] {
        let r = [
            x[0] - self.position[0],
            x[1] - self.position[1],
            x[2] - self.position[2],
        ];
        let w = cross(self.omega, r);
        [
            self.velocity[0] + w[0],
            self.velocity[1] + w[1],
            self.velocity[2] + w[2],
        ]
    }
}

/// One sample of a motion schedule: rotation angle about the schedule's axis (radians) and
/// displacement of the reference point (cells), at time `t` (steps).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub t: f64,
    #[serde(default)]
    pub angle: f64,
    #[serde(default)]
    pub displacement: [f64; 3],
}

/// A user time function `t -> RigidState` (time in steps). The returned velocities must be the
/// time derivatives of the returned pose; the solver does not differentiate it.
#[derive(Clone)]
pub struct MotionFn(pub Arc<dyn Fn(f64) -> RigidState + Send + Sync>);

impl fmt::Debug for MotionFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MotionFn(..)")
    }
}

impl PartialEq for MotionFn {
    fn eq(&self, other: &MotionFn) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

fn z_axis() -> [f64; 3] {
    [0.0, 0.0, 1.0]
}

/// Prescribed rigid motion, lattice units (see the module doc).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Motion {
    /// Never moves (a body with the moving-wall machinery and zero wall velocity).
    Fixed,
    /// Constant rotation `omega` (radians per step) about `axis` through `center`, plus a
    /// constant translation `velocity` of that centre (cells per step). With `ramp > 0` both
    /// speeds rise smoothly from 0 over `ramp` steps (smoothstep `3 s^2 - 2 s^3`, so the
    /// acceleration is finite and no pressure shock is launched).
    Steady {
        #[serde(default)]
        center: [f64; 3],
        #[serde(default = "z_axis")]
        axis: [f64; 3],
        #[serde(default)]
        omega: f64,
        #[serde(default)]
        velocity: [f64; 3],
        #[serde(default)]
        ramp: f64,
    },
    /// Sampled schedule: angle about `axis` through `center` and displacement of `center`
    /// at increasing times, interpolated by cubic Hermite splines with finite-difference
    /// (Catmull-Rom) tangents, so position and velocity are continuous. Outside the sampled
    /// range the motion continues linearly with the end tangent (a rotor keeps spinning).
    Schedule {
        #[serde(default)]
        center: [f64; 3],
        #[serde(default = "z_axis")]
        axis: [f64; 3],
        samples: Vec<Sample>,
    },
    /// Any time function (not serializable).
    #[serde(skip)]
    Function(MotionFn),
}

impl Motion {
    /// Constant rotation about `axis` through `center`.
    pub fn rotation(center: [f64; 3], axis: [f64; 3], omega: f64) -> Motion {
        Motion::Steady {
            center,
            axis,
            omega,
            velocity: [0.0; 3],
            ramp: 0.0,
        }
    }

    /// Constant translation; `center` is the torque reference point.
    pub fn translation(center: [f64; 3], velocity: [f64; 3]) -> Motion {
        Motion::Steady {
            center,
            axis: z_axis(),
            omega: 0.0,
            velocity,
            ramp: 0.0,
        }
    }

    /// The same motion with a spin-up ramp of `steps` (only for [`Motion::Steady`]).
    pub fn with_ramp(self, steps: f64) -> Motion {
        match self {
            Motion::Steady {
                center,
                axis,
                omega,
                velocity,
                ..
            } => Motion::Steady {
                center,
                axis,
                omega,
                velocity,
                ramp: steps,
            },
            m => m,
        }
    }

    /// A schedule from angular speed samples `(t, omega)` (an rpm log), integrated to angles
    /// with the trapezoid rule; no translation.
    pub fn from_rates(center: [f64; 3], axis: [f64; 3], rates: &[(f64, f64)]) -> Motion {
        let mut samples = Vec::with_capacity(rates.len());
        let mut angle = 0.0;
        for (k, &(t, w)) in rates.iter().enumerate() {
            if k > 0 {
                let (t0, w0) = rates[k - 1];
                angle += 0.5 * (w + w0) * (t - t0);
            }
            samples.push(Sample {
                t,
                angle,
                displacement: [0.0; 3],
            });
        }
        Motion::Schedule {
            center,
            axis,
            samples,
        }
    }

    /// The function form.
    pub fn function(f: impl Fn(f64) -> RigidState + Send + Sync + 'static) -> Motion {
        Motion::Function(MotionFn(Arc::new(f)))
    }

    /// Unit rotation axis, when the motion has one.
    pub fn axis(&self) -> Option<[f64; 3]> {
        match self {
            Motion::Steady { axis, .. } | Motion::Schedule { axis, .. } => Some(unit(*axis)),
            _ => None,
        }
    }

    /// Checks the parameters (finite values, non-zero axis, increasing sample times).
    pub fn validate(&self) -> Result<(), EngineError> {
        let bad = |m: &str| Err(EngineError::new("bad_parameter", m.to_string()));
        let finite = |v: &[f64]| v.iter().all(|x| x.is_finite());
        match self {
            Motion::Fixed | Motion::Function(_) => Ok(()),
            Motion::Steady {
                center,
                axis,
                omega,
                velocity,
                ramp,
            } => {
                if !finite(center) || !finite(axis) || !finite(velocity) || !omega.is_finite() {
                    return bad("motion values must be finite");
                }
                if axis.iter().all(|a| *a == 0.0) {
                    return bad("motion axis must not be zero");
                }
                if !(ramp.is_finite() && *ramp >= 0.0) {
                    return bad("ramp must be zero or positive");
                }
                Ok(())
            }
            Motion::Schedule {
                center,
                axis,
                samples,
            } => {
                if !finite(center) || !finite(axis) {
                    return bad("motion values must be finite");
                }
                if axis.iter().all(|a| *a == 0.0) {
                    return bad("motion axis must not be zero");
                }
                if samples.is_empty() {
                    return bad("a schedule needs at least one sample");
                }
                for (k, s) in samples.iter().enumerate() {
                    if !s.t.is_finite() || !s.angle.is_finite() || !finite(&s.displacement) {
                        return bad("schedule values must be finite");
                    }
                    if k > 0 && s.t <= samples[k - 1].t {
                        return bad("schedule times must increase strictly");
                    }
                }
                Ok(())
            }
        }
    }

    /// Pose and velocity at time `t` (steps).
    pub fn state(&self, t: f64) -> RigidState {
        match self {
            Motion::Fixed => RigidState::identity(),
            Motion::Steady {
                center,
                axis,
                omega,
                velocity,
                ramp,
            } => {
                let a = unit(*axis);
                let t = t.max(0.0);
                // Travelled "time" and speed factor of the ramp: the speed follows
                // smoothstep(t / T), so the distance is T (s^3 - s^4 / 2) during the ramp.
                let (big_t, speed) = if *ramp > 0.0 && t < *ramp {
                    let s = t / ramp;
                    (ramp * (s * s * s - 0.5 * s * s * s * s), s * s * (3.0 - 2.0 * s))
                } else if *ramp > 0.0 {
                    (t - 0.5 * ramp, 1.0)
                } else {
                    (t, 1.0)
                };
                RigidState {
                    rotation: rotation(a, omega * big_t),
                    reference: *center,
                    position: [
                        center[0] + velocity[0] * big_t,
                        center[1] + velocity[1] * big_t,
                        center[2] + velocity[2] * big_t,
                    ],
                    omega: [
                        a[0] * omega * speed,
                        a[1] * omega * speed,
                        a[2] * omega * speed,
                    ],
                    velocity: [
                        velocity[0] * speed,
                        velocity[1] * speed,
                        velocity[2] * speed,
                    ],
                }
            }
            Motion::Schedule {
                center,
                axis,
                samples,
            } => {
                let a = unit(*axis);
                let (y, dy) = hermite(samples, t);
                RigidState {
                    rotation: rotation(a, y[0]),
                    reference: *center,
                    position: [center[0] + y[1], center[1] + y[2], center[2] + y[3]],
                    omega: [a[0] * dy[0], a[1] * dy[0], a[2] * dy[0]],
                    velocity: [dy[1], dy[2], dy[3]],
                }
            }
            Motion::Function(f) => (f.0)(t),
        }
    }
}

fn sample_vec(s: &Sample) -> [f64; 4] {
    [
        s.angle,
        s.displacement[0],
        s.displacement[1],
        s.displacement[2],
    ]
}

/// Catmull-Rom tangent at sample `k` (one-sided at the ends).
fn tangent(s: &[Sample], k: usize) -> [f64; 4] {
    let n = s.len();
    if n < 2 {
        return [0.0; 4];
    }
    let (i, j) = if k == 0 {
        (0, 1)
    } else if k == n - 1 {
        (n - 2, n - 1)
    } else {
        (k - 1, k + 1)
    };
    let (a, b) = (sample_vec(&s[i]), sample_vec(&s[j]));
    let dt = s[j].t - s[i].t;
    [
        (b[0] - a[0]) / dt,
        (b[1] - a[1]) / dt,
        (b[2] - a[2]) / dt,
        (b[3] - a[3]) / dt,
    ]
}

/// Value and time derivative of the schedule at `t`.
fn hermite(s: &[Sample], t: f64) -> ([f64; 4], [f64; 4]) {
    let n = s.len();
    if n == 1 {
        return (sample_vec(&s[0]), [0.0; 4]);
    }
    let lin = |k: usize| {
        let y = sample_vec(&s[k]);
        let m = tangent(s, k);
        let dt = t - s[k].t;
        (
            [
                y[0] + m[0] * dt,
                y[1] + m[1] * dt,
                y[2] + m[2] * dt,
                y[3] + m[3] * dt,
            ],
            m,
        )
    };
    if t <= s[0].t {
        return lin(0);
    }
    if t >= s[n - 1].t {
        return lin(n - 1);
    }
    let k = s.partition_point(|x| x.t <= t) - 1;
    let (t0, t1) = (s[k].t, s[k + 1].t);
    let h = t1 - t0;
    let u = (t - t0) / h;
    let (y0, y1) = (sample_vec(&s[k]), sample_vec(&s[k + 1]));
    let (m0, m1) = (tangent(s, k), tangent(s, k + 1));
    let (u2, u3) = (u * u, u * u * u);
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = u3 - u2;
    let d00 = 6.0 * u2 - 6.0 * u;
    let d10 = 3.0 * u2 - 4.0 * u + 1.0;
    let d01 = -6.0 * u2 + 6.0 * u;
    let d11 = 3.0 * u2 - 2.0 * u;
    let mut y = [0.0; 4];
    let mut dy = [0.0; 4];
    for i in 0..4 {
        y[i] = h00 * y0[i] + h10 * h * m0[i] + h01 * y1[i] + h11 * h * m1[i];
        dy[i] = (d00 * y0[i] + d10 * h * m0[i] + d01 * y1[i] + d11 * h * m1[i]) / h;
    }
    (y, dy)
}

/// What the solver needs from a body's geometry, in the geometry's own frame and units.
pub trait BodyGeometry: Send + Sync {
    /// Whether the point is inside (solid).
    fn contains(&self, p: [f64; 3]) -> bool;
    /// First `t >= 0` at which the ray `p + t d` (from a point outside) meets the surface, if
    /// known. `None` keeps halfway bounce-back on that link.
    fn ray_hit(&self, _p: [f64; 3], _d: [f64; 3]) -> Option<f64> {
        None
    }
}

impl BodyGeometry for Shape {
    fn contains(&self, p: [f64; 3]) -> bool {
        Shape::contains(self, p)
    }
    fn ray_hit(&self, p: [f64; 3], d: [f64; 3]) -> Option<f64> {
        Shape::ray_hit(self, p, d)
    }
}

/// Union of shapes.
impl BodyGeometry for Vec<Shape> {
    fn contains(&self, p: [f64; 3]) -> bool {
        self.iter().any(|s| s.contains(p))
    }
    fn ray_hit(&self, p: [f64; 3], d: [f64; 3]) -> Option<f64> {
        self.iter()
            .filter_map(|s| s.ray_hit(p, d))
            .min_by(f64::total_cmp)
    }
}

/// A geometry given by an inside test only (staircase walls).
pub struct InsideFn<F>(pub F);

impl<F: Fn([f64; 3]) -> bool + Send + Sync> BodyGeometry for InsideFn<F> {
    fn contains(&self, p: [f64; 3]) -> bool {
        (self.0)(p)
    }
}

/// Bounding box of a primitive, when it is bounded (an unbounded cylinder or an unknown
/// variant gives `None`).
pub fn shape_bounds(s: &Shape) -> Option<([f64; 3], [f64; 3])> {
    match s {
        Shape::Box { min, max } => Some((*min, *max)),
        Shape::Sphere { center, radius } => Some((
            [center[0] - radius, center[1] - radius, center[2] - radius],
            [center[0] + radius, center[1] + radius, center[2] + radius],
        )),
        Shape::Cylinder {
            center,
            radius,
            length: Some(l),
            ..
        } => {
            // Bounding sphere of the finite cylinder (enough for a sweep box).
            let r = (radius * radius + 0.25 * l * l).sqrt();
            Some((
                [center[0] - r, center[1] - r, center[2] - r],
                [center[0] + r, center[1] + r, center[2] + r],
            ))
        }
        _ => None,
    }
}

/// How the solver represents the wall of a body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallModel {
    /// Re-voxelized every step: cells inside are solid, links into them take Bouzidi's
    /// interpolated bounce-back with the moving-wall term, uncovered cells are refilled. The
    /// default.
    #[default]
    BounceBack,
    /// Partially saturated cells (Noble and Torczynski 1998): every cell keeps its populations
    /// and gets a solid fraction from the sub-cell overlap of the body; the collision blends the
    /// fluid operator with a solid operator at the local body velocity. No cell ever flips.
    /// CPU only.
    Psm,
}

/// Default sub-samples per axis and cell for the PSM solid fraction (4 x 4 x 4 points).
pub const PSM_SAMPLES: usize = 4;

/// The PSM weight `B(eps)` of the solid collision (Noble and Torczynski 1998 give both).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PsmWeighting {
    /// `B = eps (tau - 1/2) / ((1 - eps) + (tau - 1/2))`, the paper's second form, which keeps
    /// the effective wall independent of the viscosity. The default.
    #[default]
    Tau,
    /// `B = eps`, the paper's first form: no steep rise near `eps = 1` at low `tau`, so less
    /// load fluctuation as a wall crosses cells, but a viscosity-dependent wall.
    Linear,
}

/// How the PSM solid fraction of a cell near the surface is measured, with `n` the
/// sub-samples per axis ([`Body::psm_samples`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PsmFraction {
    /// Covered length of `n x n` segments across the cell along each axis (inside test at
    /// `n + 1` points per segment, crossings refined by bisection), the three axes weighted by
    /// the square of their crossing counts. Continuous in the pose: the fraction moves with
    /// the wall instead of stepping by `1 / n^3`. About seven times the inside tests of
    /// `Points`. The default.
    #[default]
    Lines,
    /// Share of `n^3` sub-points inside: steps of `1 / n^3` as the wall moves.
    Points,
}

/// A rigid body: geometry plus motion.
#[derive(Clone)]
pub struct Body {
    geometry: Arc<dyn BodyGeometry>,
    /// The prescribed motion.
    pub motion: Motion,
    /// Wall model (default [`WallModel::BounceBack`]).
    pub wall: WallModel,
    /// PSM sub-samples per axis and cell.
    pub psm_samples: usize,
    /// PSM solid fraction estimator.
    pub psm_fraction: PsmFraction,
    /// PSM weight of the solid collision.
    pub psm_weighting: PsmWeighting,
    /// Bounding box in the geometry's frame and units; `None` sweeps the whole domain every
    /// step (correct, slow on big grids).
    pub bounds: Option<([f64; 3], [f64; 3])>,
    /// Grid map: geometry point = `origin + (b + 1/2) h` for the lattice body point `b`.
    h: f64,
    origin: [f64; 3],
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Body")
            .field("motion", &self.motion)
            .field("wall", &self.wall)
            .field("psm_samples", &self.psm_samples)
            .field("psm_fraction", &self.psm_fraction)
            .field("psm_weighting", &self.psm_weighting)
            .field("bounds", &self.bounds)
            .field("h", &self.h)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl Body {
    /// A body whose geometry is in lattice coordinates (cell centres at integer points).
    pub fn new(geometry: impl BodyGeometry + 'static, motion: Motion) -> Body {
        Body::from_arc(Arc::new(geometry), motion)
    }

    /// Same, from a shared geometry.
    pub fn from_arc(geometry: Arc<dyn BodyGeometry>, motion: Motion) -> Body {
        Body {
            geometry,
            motion,
            wall: WallModel::BounceBack,
            psm_samples: PSM_SAMPLES,
            psm_fraction: PsmFraction::Lines,
            psm_weighting: PsmWeighting::Tau,
            bounds: None,
            h: 1.0,
            origin: [-0.5; 3],
        }
    }

    /// Union of primitives, bounds taken from them when they are all bounded.
    pub fn shapes(shapes: Vec<Shape>, motion: Motion) -> Body {
        let mut bounds: Option<([f64; 3], [f64; 3])> = None;
        let mut all = true;
        for s in &shapes {
            match shape_bounds(s) {
                Some((a, b)) => {
                    bounds = Some(match bounds {
                        None => (a, b),
                        Some((lo, hi)) => (
                            [lo[0].min(a[0]), lo[1].min(a[1]), lo[2].min(a[2])],
                            [hi[0].max(b[0]), hi[1].max(b[1]), hi[2].max(b[2])],
                        ),
                    })
                }
                None => all = false,
            }
        }
        let mut b = Body::new(shapes, motion);
        b.bounds = if all { bounds } else { None };
        b
    }

    /// The geometry is in its own units on a grid of edge `h` whose corner is at `origin`
    /// (the convention of [`crate::geometry::voxelize`]).
    pub fn on_grid(mut self, h: f64, origin: [f64; 3]) -> Body {
        self.h = h;
        self.origin = origin;
        self
    }

    /// Sets the wall model.
    pub fn with_wall(mut self, wall: WallModel) -> Body {
        self.wall = wall;
        self
    }

    /// Sets the PSM sub-samples per axis and cell (1 to 16).
    pub fn with_psm_samples(mut self, n: usize) -> Body {
        self.psm_samples = n;
        self
    }

    /// Sets the PSM solid fraction estimator.
    pub fn with_psm_fraction(mut self, f: PsmFraction) -> Body {
        self.psm_fraction = f;
        self
    }

    /// Sets the PSM weight of the solid collision.
    pub fn with_psm_weighting(mut self, w: PsmWeighting) -> Body {
        self.psm_weighting = w;
        self
    }

    /// Sets the bounding box (geometry frame and units).
    pub fn with_bounds(mut self, min: [f64; 3], max: [f64; 3]) -> Body {
        self.bounds = Some((min, max));
        self
    }

    fn to_geometry(&self, b: [f64; 3]) -> [f64; 3] {
        [
            self.origin[0] + (b[0] + 0.5) * self.h,
            self.origin[1] + (b[1] + 0.5) * self.h,
            self.origin[2] + (b[2] + 0.5) * self.h,
        ]
    }

    /// Inside test at a lattice body-frame point.
    pub fn contains(&self, b: [f64; 3]) -> bool {
        self.geometry.contains(self.to_geometry(b))
    }

    /// Ray hit from a lattice body-frame point along a lattice body-frame direction.
    pub fn ray_hit(&self, b: [f64; 3], d: [f64; 3]) -> Option<f64> {
        let h = self.h;
        self.geometry
            .ray_hit(self.to_geometry(b), [d[0] * h, d[1] * h, d[2] * h])
    }

    /// Bounding box in lattice body-frame coordinates.
    pub fn lattice_bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        self.bounds.map(|(lo, hi)| {
            let m = |g: [f64; 3]| {
                [
                    (g[0] - self.origin[0]) / self.h - 0.5,
                    (g[1] - self.origin[1]) / self.h - 0.5,
                    (g[2] - self.origin[2]) / self.h - 0.5,
                ]
            };
            (m(lo), m(hi))
        })
    }

    /// Validates the motion and the grid map.
    pub fn validate(&self) -> Result<(), EngineError> {
        if !(self.h > 0.0 && self.h.is_finite()) || self.origin.iter().any(|v| !v.is_finite()) {
            return Err(EngineError::new("bad_parameter", "bad body grid map"));
        }
        if !(1..=16).contains(&self.psm_samples) {
            return Err(EngineError::new(
                "bad_parameter",
                "psm_samples must be between 1 and 16",
            ));
        }
        self.motion.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < tol)
    }

    #[test]
    fn steady_rotation_pose_and_velocity() {
        let m = Motion::rotation([1.0, 2.0, 0.0], [0.0, 0.0, 2.0], 0.1);
        let s = m.state(5.0);
        // A point one cell along +x from the centre has turned by 0.5 rad.
        let x = s.to_world([2.0, 2.0, 0.0]);
        assert!(close(x, [1.0 + 0.5f64.cos(), 2.0 + 0.5f64.sin(), 0.0], 1e-14));
        assert!(close(s.to_body(x), [2.0, 2.0, 0.0], 1e-14));
        let v = s.velocity_at(x);
        assert!(close(v, [-0.1 * 0.5f64.sin(), 0.1 * 0.5f64.cos(), 0.0], 1e-14));
    }

    #[test]
    fn ramp_is_smooth_and_reaches_speed() {
        let m = Motion::translation([0.0; 3], [0.02, 0.0, 0.0]).with_ramp(100.0);
        let s0 = m.state(0.0);
        assert_eq!(s0.velocity[0], 0.0);
        let s = m.state(100.0);
        assert!((s.velocity[0] - 0.02).abs() < 1e-15);
        assert!((s.position[0] - 0.02 * 50.0).abs() < 1e-12);
        // Velocity is the derivative of the position.
        for t in [10.0, 50.0, 99.0, 150.0] {
            let e = 1e-4;
            let d = (m.state(t + e).position[0] - m.state(t - e).position[0]) / (2.0 * e);
            assert!((d - m.state(t).velocity[0]).abs() < 1e-9, "t {t}");
        }
    }

    #[test]
    fn schedule_interpolates_and_differentiates() {
        let m = Motion::from_rates(
            [0.0; 3],
            [0.0, 0.0, 1.0],
            &[(0.0, 0.0), (10.0, 0.1), (20.0, 0.1), (30.0, 0.2)],
        );
        m.validate().unwrap();
        for t in [-1.0, 3.0, 10.0, 15.0, 25.5, 40.0] {
            let e = 1e-5;
            let a = |t: f64| {
                let r = m.state(t).rotation;
                r[1][0].atan2(r[0][0])
            };
            let d = (a(t + e) - a(t - e)) / (2.0 * e);
            assert!((d - m.state(t).omega[2]).abs() < 1e-7, "t {t}: {d}");
        }
        let bad = Motion::Schedule {
            center: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            samples: vec![
                Sample {
                    t: 1.0,
                    angle: 0.0,
                    displacement: [0.0; 3],
                },
                Sample {
                    t: 1.0,
                    angle: 1.0,
                    displacement: [0.0; 3],
                },
            ],
        };
        assert!(bad.validate().is_err());
    }
}
