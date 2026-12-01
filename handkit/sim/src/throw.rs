//! Throws (ballistic flight with quadratic drag), the thrower's aim, the perception model (noisy
//! positions at 60 Hz with latency and dropouts) and the trajectory estimator (extended Kalman
//! filter with drag).

use serde::Serialize;
use viaform_kin::math::{Rng, Vec3};
use viaform_kin::nalgebra::{Matrix3, Matrix6, Vector6};

pub const G: f64 = 9.81;

/// Acceleration of a ball with drag factor `k` (1/m): `g - k |v| v`.
pub fn accel(v: &Vec3, k: f64) -> Vec3 {
    Vec3::new(0.0, 0.0, -G) - v * (k * v.norm())
}

/// RK4 step of the ballistic state.
pub fn flight_step(p: &mut Vec3, v: &mut Vec3, k: f64, dt: f64) {
    let (p0, v0) = (*p, *v);
    let a1 = accel(&v0, k);
    let v2 = v0 + a1 * (dt / 2.0);
    let a2 = accel(&v2, k);
    let v3 = v0 + a2 * (dt / 2.0);
    let a3 = accel(&v3, k);
    let v4 = v0 + a3 * dt;
    let a4 = accel(&v4, k);
    *p = p0 + (v0 + v2 * 2.0 + v3 * 2.0 + v4) * (dt / 6.0);
    *v = v0 + (a1 + a2 * 2.0 + a3 * 2.0 + a4) * (dt / 6.0);
}

/// One throw: release point and velocity, the point the thrower aimed at.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Throw {
    pub p0: [f64; 3],
    pub v0: [f64; 3],
    pub aim: [f64; 3],
    pub distance: f64,
    pub speed: f64,
}

/// Catch window: the thrower aims at the nominal cup (ball centre 34 mm in front of the palm
/// pad, neutral wrist, hand upright on the stand facing the thrower); the ball centre crosses
/// the vertical plane through the cup, facing the thrower, uniformly inside a disc of this
/// radius around the cup, m (times `spread`). The wrist moves the cup about 27 mm one way and 40 mm
/// the other across (deviation -20 to 30 deg, 80 mm lever) and tilts the palm up to 60 deg toward a descending ball
/// (extension); a disc of 50 mm is a person tossing gently from 2 to 4 m who hits a 10 cm circle.
pub const WINDOW_R: f64 = 0.050;

/// A gentle toss from 2 to 4 m, like a person tossing a ball to a hand: release 0.9 to 1.5 m
/// high within +-15 deg of the hand's axis, an arc whose apex is 0.15 to 0.7 m above the
/// higher of the release and the aim; the release velocity is found by shooting with the
/// nominal drag `k_nominal` so the nominal ball passes through the aim point.
pub fn sample_throw(r: &mut Rng, spread: f64, k_nominal: f64, cup: &Vec3) -> Throw {
    // Uniform in the disc (vertical plane facing the thrower: offsets along y and z).
    let rr = WINDOW_R * spread * r.uniform().sqrt();
    let th = r.range(0.0, std::f64::consts::TAU);
    let aim = cup + Vec3::new(0.0, rr * th.cos(), rr * th.sin());
    let d = r.range(2.0, 4.0);
    let psi = r.range(-15.0, 15.0).to_radians();
    let h = r.range(0.9, 1.5);
    let p0 = Vec3::new(aim.x + d * psi.cos(), aim.y + d * psi.sin(), h);
    let apex = h.max(aim.z) + r.range(0.15, 0.7);
    let vz0 = (2.0 * G * (apex - h)).sqrt();
    let tf = vz0 / G + (2.0 * (apex - aim.z) / G).sqrt();
    let mut v0 = (aim - p0 - Vec3::new(0.0, 0.0, -0.5 * G * tf * tf)) / tf;
    for _ in 0..8 {
        let (mut p, mut v) = (p0, v0);
        let n = (tf / 0.002).ceil() as usize;
        let dt = tf / n as f64;
        for _ in 0..n {
            flight_step(&mut p, &mut v, k_nominal, dt);
        }
        v0 += (aim - p) / tf;
    }
    Throw { p0: p0.into(), v0: v0.into(), aim: aim.into(), distance: (aim - p0).norm(), speed: v0.norm() }
}

/// Camera model parameters.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Perception {
    pub rate_hz: f64,
    pub latency: f64,
    pub sigma: f64,
    pub dropout: f64,
}

impl Default for Perception {
    fn default() -> Self {
        Perception { rate_hz: 60.0, latency: 0.030, sigma: 0.004, dropout: 0.10 }
    }
}

/// A measurement as the controller receives it.
#[derive(Clone, Copy, Debug)]
pub struct Meas {
    /// Time the image was taken (the controller assumes nominal latency to stamp it).
    pub t_stamp: f64,
    /// Time it becomes available.
    pub t_avail: f64,
    pub p: Vec3,
}

/// The camera: samples the true ball at its frame times and queues noisy measurements.
pub struct Camera {
    pub cfg: Perception,
    pub nominal_latency: f64,
    next_frame: f64,
    pub queue: Vec<Meas>,
    rng: Rng,
}

impl Camera {
    pub fn new(cfg: Perception, nominal_latency: f64, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let phase = rng.range(0.0, 1.0 / cfg.rate_hz);
        Camera { cfg, nominal_latency, next_frame: phase, queue: vec![], rng }
    }
    /// Called every physics step with the true ball position.
    pub fn observe(&mut self, t: f64, p: &Vec3) {
        if t + 1e-12 >= self.next_frame {
            self.next_frame += 1.0 / self.cfg.rate_hz;
            if self.rng.uniform() < self.cfg.dropout {
                return;
            }
            let n = Vec3::new(self.rng.normal(), self.rng.normal(), self.rng.normal()) * self.cfg.sigma;
            // Small frame-to-frame jitter of the actual latency.
            let lat = self.cfg.latency + self.rng.range(-0.002, 0.002);
            self.queue.push(Meas { t_stamp: t + lat - self.nominal_latency, t_avail: t + lat, p: p + n });
        }
    }
    /// Measurements available at time `t`, oldest first (removed from the queue).
    pub fn take(&mut self, t: f64) -> Vec<Meas> {
        let (ready, rest): (Vec<Meas>, Vec<Meas>) = self.queue.iter().partition(|m| m.t_avail <= t);
        self.queue = rest;
        ready
    }
}

/// Extended Kalman filter on `[p, v]` with gravity and quadratic drag.
#[derive(Clone, Debug)]
pub struct Ekf {
    pub k: f64,
    pub t: f64,
    pub x: Vector6<f64>,
    pub p: Matrix6<f64>,
    pub n: usize,
    first: Option<(f64, Vec3)>,
    pub sigma: f64,
    pub q_acc: f64,
}

impl Ekf {
    pub fn new(k: f64, sigma: f64) -> Self {
        Ekf { k, t: 0.0, x: Vector6::zeros(), p: Matrix6::identity(), n: 0, first: None, sigma, q_acc: 0.6 }
    }

    pub fn ready(&self) -> bool {
        self.n >= 3
    }

    fn predict(&mut self, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let steps = (dt / 0.004).ceil().max(1.0) as usize;
        let h = dt / steps as f64;
        for _ in 0..steps {
            let v = Vec3::new(self.x[3], self.x[4], self.x[5]);
            let sp = v.norm().max(1e-6);
            // d a / d v = -k (|v| I + v v^T / |v|).
            let da = -(Matrix3::identity() * sp + v * v.transpose() / sp) * self.k;
            let mut f = Matrix6::identity();
            f.fixed_view_mut::<3, 3>(0, 3).copy_from(&(Matrix3::identity() * h));
            f.fixed_view_mut::<3, 3>(3, 3).copy_from(&(Matrix3::identity() + da * h));
            let mut p = Vec3::new(self.x[0], self.x[1], self.x[2]);
            let mut vv = v;
            flight_step(&mut p, &mut vv, self.k, h);
            self.x = Vector6::new(p.x, p.y, p.z, vv.x, vv.y, vv.z);
            let qa = self.q_acc * self.q_acc;
            let mut q = Matrix6::zeros();
            q.fixed_view_mut::<3, 3>(0, 0).copy_from(&(Matrix3::identity() * (qa * h * h * h / 3.0)));
            q.fixed_view_mut::<3, 3>(0, 3).copy_from(&(Matrix3::identity() * (qa * h * h / 2.0)));
            q.fixed_view_mut::<3, 3>(3, 0).copy_from(&(Matrix3::identity() * (qa * h * h / 2.0)));
            q.fixed_view_mut::<3, 3>(3, 3).copy_from(&(Matrix3::identity() * (qa * h)));
            self.p = f * self.p * f.transpose() + q;
        }
        self.t += dt;
    }

    /// Adds a measurement (stamped time, position).
    pub fn update(&mut self, m: &Meas) {
        self.n += 1;
        match self.first {
            None => {
                self.first = Some((m.t_stamp, m.p));
                self.t = m.t_stamp;
                self.x = Vector6::new(m.p.x, m.p.y, m.p.z, 0.0, 0.0, 0.0);
                return;
            }
            Some((t1, p1)) if self.n == 2 => {
                let dt = (m.t_stamp - t1).max(1e-3);
                let v = (m.p - p1) / dt;
                self.t = m.t_stamp;
                self.x = Vector6::new(m.p.x, m.p.y, m.p.z, v.x, v.y, v.z);
                let s2 = self.sigma * self.sigma;
                let mut p = Matrix6::zeros();
                p.fixed_view_mut::<3, 3>(0, 0).copy_from(&(Matrix3::identity() * s2));
                p.fixed_view_mut::<3, 3>(3, 3).copy_from(&(Matrix3::identity() * (2.0 * s2 / (dt * dt) + 0.25)));
                p.fixed_view_mut::<3, 3>(0, 3).copy_from(&(Matrix3::identity() * (s2 / dt)));
                p.fixed_view_mut::<3, 3>(3, 0).copy_from(&(Matrix3::identity() * (s2 / dt)));
                self.p = p;
                return;
            }
            _ => {}
        }
        self.predict(m.t_stamp - self.t);
        let r = Matrix3::identity() * (self.sigma * self.sigma);
        let pxx = self.p.fixed_view::<3, 3>(0, 0).into_owned();
        let s = pxx + r;
        let Some(si) = s.try_inverse() else { return };
        let k = self.p.fixed_view::<6, 3>(0, 0).into_owned() * si;
        let innov = m.p - Vec3::new(self.x[0], self.x[1], self.x[2]);
        self.x += k * innov;
        let mut ikh = Matrix6::identity();
        let left = ikh.fixed_view::<6, 3>(0, 0) - k;
        ikh.fixed_view_mut::<6, 3>(0, 0).copy_from(&left);
        self.p = ikh * self.p;
        self.p = (self.p + self.p.transpose()) * 0.5;
    }

    /// Predicted positions and velocities from the filter time, at `dt` spacing, `n` samples
    /// (`[0]` is the state predicted to `t0`).
    pub fn rollout(&self, t0: f64, dt: f64, n: usize) -> Vec<(f64, Vec3, Vec3)> {
        let mut p = Vec3::new(self.x[0], self.x[1], self.x[2]);
        let mut v = Vec3::new(self.x[3], self.x[4], self.x[5]);
        let mut t = self.t;
        let lead = t0 - t;
        if lead > 0.0 {
            let k = (lead / 0.004).ceil() as usize;
            let h = lead / k as f64;
            for _ in 0..k {
                flight_step(&mut p, &mut v, self.k, h);
            }
            t = t0;
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push((t, p, v));
            let k = 2;
            for _ in 0..k {
                flight_step(&mut p, &mut v, self.k, dt / k as f64);
            }
            t += dt;
        }
        out
    }

    /// Position standard deviation (sqrt of the trace / 3), m.
    pub fn pos_std(&self) -> f64 {
        ((self.p[(0, 0)] + self.p[(1, 1)] + self.p[(2, 2)]) / 3.0).sqrt()
    }
}
