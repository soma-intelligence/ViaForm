//! Far-field noise from flow surfaces: Ffowcs Williams and Hawkings, Farassat 1A (VF-49).
//!
//! This module takes sampled surface data (pressure, density and velocity over time on a set of
//! flat panels) and returns the acoustic pressure at observers, then turns pressure histories
//! into spectra, levels and psychoacoustic metrics. It does not depend on the solver: a solver
//! hands it one closure per time step (`Surface::record_permeable`), or the caller fills the
//! arrays directly. See the acoustics section of `docs/fluid/ENGINE.md` for the validation.
//!
//! # Frames
//!
//! The *body frame* is the inertial frame in which the surface motion ([`Motion`]) and the flow
//! data are described (the solver frame). It translates at the constant flight velocity
//! [`Medium::flight`] relative to the undisturbed medium, so far from the body the fluid moves at
//! `-flight` in the body frame. The *medium frame* is the frame in which the undisturbed fluid
//! is at rest; the two coincide at t = 0. All the FW-H algebra runs in the medium frame:
//! a body-frame point `x_b` at time t sits at `x_b + flight t`, a body-frame velocity `u_b` is
//! `u_b + flight` in the medium frame. An [`Observer`] is either fixed in the body frame (wind
//! tunnel, or a microphone carried by the aircraft) or fixed in the medium frame (a ground
//! microphone in still air, which hears the Doppler shift).
//!
//! # Formulation
//!
//! Ffowcs Williams and Hawkings (1969) with the surface sources of Di Francescantonio (1997) for
//! a permeable surface, in Farassat's formulation 1A (Farassat 2007, NASA/TM-2007-214853,
//! eqs. 4 to 6; Brentner and Farassat 2003, Prog. Aerosp. Sci. 39). Quadrupoles outside the
//! surface are neglected. With rho0, c the medium density and sound speed, v the surface
//! velocity, u the fluid velocity and rho the fluid density (all in the medium frame), p' the
//! pressure minus p0, n the unit outward normal:
//!
//! ```text
//! Q   = rho0 v_n + rho (u_n - v_n)                (permeable)    Q   = rho0 v_n    (solid)
//! L_i = p' n_i + rho u_i (u_n - v_n)              (permeable)    L_i = p' n_i      (solid)
//!
//! 4 pi p_T = Qdot / (r (1 - M_r)^2) + Q (r Mdot_r + c (M_r - M^2)) / (r^2 (1 - M_r)^3)
//!
//! 4 pi p_L = Ldot_r / (c r (1 - M_r)^2) + (L_r - L_M) / (r^2 (1 - M_r)^2)
//!          + L_r (r Mdot_r + c (M_r - M^2)) / (c r^2 (1 - M_r)^3)
//! ```
//!
//! each term multiplied by the panel area and summed over panels, at the retarded (emission)
//! time tau of each panel. M = v / c, r = x - y, r_hat = r / |r|, M_r = M . r_hat,
//! Mdot_r = (dv/dtau / c) . r_hat, L_r = L . r_hat, L_M = L . M, Ldot_r = (dL/dtau) . r_hat,
//! Qdot = dQ/dtau (so the rotation of n is included). The solid variant is the permeable one
//! with u = v on the surface, where p' is the surface pressure and L the force per unit area
//! on the fluid. Thickness `p_T` and loading `p_L` are returned separately; for a permeable
//! surface the split is formal (both contain the flow inside the surface).
//!
//! # Algorithm
//!
//! Source-time dominant (Brentner and Farassat 2003, section 5; Casalino 2003, J. Sound Vib.
//! 261): for every panel and source sample tau_k, the reception time is solved in closed form
//! (a quadratic, also for a moving observer), the integrand is evaluated there, and each panel's
//! irregularly spaced (t_k, value) series is interpolated onto the uniform observer grid with
//! a four-point Lagrange cubic. Source-time derivatives (Qdot, Ldot, and for sampled poses also
//! the surface velocity and acceleration) are fourth-order central differences, so the first
//! and last few source samples only feed the stencils; the observer window is the reception
//! interval that every panel covers. Panels are processed in parallel.
//!
//! # Post-processing
//!
//! FFT (radix 2, Bluestein for other lengths), Welch PSD with a Hann window, narrowband SPL,
//! third-octave bands (IEC 61260 base-ten centres, ideal or Butterworth), OASPL, A-weighting (IEC 61672-1:2013),
//! tone fitting at given frequencies, Zwicker loudness (ISO 532-1:2017 stationary method),
//! sharpness (DIN 45692:2009), an Aures-type tonality and the Fastl and Zwicker psychoacoustic
//! annoyance. Formulas and references are on each function.

use rayon::prelude::*;
use std::f64::consts::PI;

/// Reference pressure for SPL, Pa.
pub const P_REF: f64 = 20e-6;

// ------------------------------------------------------------------------------------------
// Small vector helpers.

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn mat_vec(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

/// Rotation matrix by `angle` about the unit vector `axis` (Rodrigues).
pub fn rotation(axis: [f64; 3], angle: f64) -> [[f64; 3]; 3] {
    let k = scale(axis, 1.0 / norm(axis));
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [
        [c + k[0] * k[0] * t, k[0] * k[1] * t - k[2] * s, k[0] * k[2] * t + k[1] * s],
        [k[1] * k[0] * t + k[2] * s, c + k[1] * k[1] * t, k[1] * k[2] * t - k[0] * s],
        [k[2] * k[0] * t - k[1] * s, k[2] * k[1] * t + k[0] * s, c + k[2] * k[2] * t],
    ]
}

// ------------------------------------------------------------------------------------------
// Surface description.

/// The undisturbed medium.
#[derive(Clone, Copy, Debug)]
pub struct Medium {
    /// Density, kg/m^3.
    pub rho0: f64,
    /// Speed of sound, m/s.
    pub c0: f64,
    /// Ambient pressure, Pa (subtracted from the sampled pressure).
    pub p0: f64,
    /// Velocity of the body frame relative to the medium, m/s (zero: medium at rest).
    pub flight: [f64; 3],
}

impl Medium {
    /// Air at 15 C, sea level, at rest.
    pub fn air() -> Medium {
        Medium { rho0: 1.225, c0: 340.29, p0: 101_325.0, flight: [0.0; 3] }
    }
}

/// One flat surface element, in the body frame at the reference pose.
#[derive(Clone, Copy, Debug)]
pub struct Panel {
    pub centroid: [f64; 3],
    /// Unit normal pointing out of the enclosed region (into the fluid for a solid wall).
    pub normal: [f64; 3],
    /// Area, m^2.
    pub area: f64,
}

/// A rigid pose: a reference point c maps to `rotation c + translation`.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub rotation: [[f64; 3]; 3],
    pub translation: [f64; 3],
}

impl Pose {
    pub fn identity() -> Pose {
        Pose { rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], translation: [0.0; 3] }
    }
}

/// Rigid motion of the whole surface in the body frame.
#[derive(Clone, Debug)]
pub enum Motion {
    /// The surface does not move in the body frame.
    Fixed,
    /// Constant-rate rotation about `axis` through `origin`: the rotation angle at time t is
    /// `angle0 + omega t` (right-handed about `axis`). Velocity and acceleration are analytic.
    Spin { origin: [f64; 3], axis: [f64; 3], omega: f64, angle0: f64 },
    /// One pose per source sample (index k at time t0 + k dt). Velocity and acceleration are
    /// fourth-order central differences of the panel positions, so two more samples at each
    /// end only feed the stencils.
    Poses(Vec<Pose>),
}

/// Which source terms the surface carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Impermeable wall: only the pressure is sampled, the fluid moves with the wall.
    Solid,
    /// Permeable (porous) surface in the flow: density, velocity and pressure are sampled.
    Permeable,
}

/// Sampled surface data, time-major: value of panel i at source sample k is at `k * panels + i`.
#[derive(Clone, Debug)]
pub struct Surface {
    pub panels: Vec<Panel>,
    pub motion: Motion,
    pub kind: Kind,
    /// Time of sample 0, s.
    pub t0: f64,
    /// Source sample spacing, s.
    pub dt: f64,
    /// Absolute pressure, Pa.
    pub p: Vec<f64>,
    /// Absolute density, kg/m^3 (permeable only).
    pub rho: Vec<f64>,
    /// Fluid velocity in the body frame, m/s (permeable only).
    pub u: Vec<[f64; 3]>,
}

impl Surface {
    pub fn new(panels: Vec<Panel>, motion: Motion, kind: Kind, t0: f64, dt: f64) -> Surface {
        Surface { panels, motion, kind, t0, dt, p: Vec::new(), rho: Vec::new(), u: Vec::new() }
    }

    /// Number of source samples recorded so far.
    pub fn steps(&self) -> usize {
        if self.panels.is_empty() { 0 } else { self.p.len() / self.panels.len() }
    }

    /// Time of source sample k.
    pub fn time(&self, k: usize) -> f64 {
        self.t0 + k as f64 * self.dt
    }

    /// Rotation and translation of the surface at sample k (body frame).
    pub fn pose(&self, k: usize) -> Pose {
        match &self.motion {
            Motion::Fixed => Pose::identity(),
            Motion::Spin { origin, axis, omega, angle0 } => {
                let r = rotation(*axis, angle0 + omega * self.time(k));
                // y = o + R (c - o) = R c + (o - R o).
                Pose { rotation: r, translation: sub(*origin, mat_vec(&r, *origin)) }
            }
            Motion::Poses(p) => p[k.min(p.len().saturating_sub(1))],
        }
    }

    /// Body-frame centroid and outward normal of panel i at sample k.
    pub fn panel_at(&self, i: usize, k: usize) -> ([f64; 3], [f64; 3]) {
        let pose = self.pose(k);
        let pa = &self.panels[i];
        (add(mat_vec(&pose.rotation, pa.centroid), pose.translation), mat_vec(&pose.rotation, pa.normal))
    }

    /// Appends one source sample of a permeable surface: `f(point)` returns the absolute
    /// density, the body-frame fluid velocity and the absolute pressure at a body-frame panel
    /// centroid at the time of this sample. This is the hook for a solver: call it once per
    /// recorded step with a closure that probes the flow.
    pub fn record_permeable(&mut self, f: impl Fn([f64; 3]) -> (f64, [f64; 3], f64)) {
        let k = self.steps();
        for i in 0..self.panels.len() {
            let (y, _) = self.panel_at(i, k);
            let (rho, u, p) = f(y);
            self.rho.push(rho);
            self.u.push(u);
            self.p.push(p);
        }
    }

    /// Appends one source sample of a solid surface: `f(point)` is the absolute wall pressure.
    pub fn record_solid(&mut self, f: impl Fn([f64; 3]) -> f64) {
        let k = self.steps();
        for i in 0..self.panels.len() {
            let (y, _) = self.panel_at(i, k);
            self.p.push(f(y));
        }
    }
}

/// Samples a permeable surface at `steps` times t0 + k dt from `f(point, t) -> (rho, u, p)`
/// (body frame, absolute density and pressure). Once the solver can be probed, this is the
/// whole integration: a closure over the solver state.
pub fn sample_permeable(
    panels: Vec<Panel>,
    motion: Motion,
    t0: f64,
    dt: f64,
    steps: usize,
    f: impl Fn([f64; 3], f64) -> (f64, [f64; 3], f64),
) -> Surface {
    let mut s = Surface::new(panels, motion, Kind::Permeable, t0, dt);
    for k in 0..steps {
        let t = s.time(k);
        s.record_permeable(|y| f(y, t));
    }
    s
}

/// Closed box around `center` with half sizes `half`, `n[a]` panels along axis a, outward
/// normals. Face x = +-half[0] carries n[1] x n[2] panels, and so on: 2 (n0 n1 + n1 n2 + n2 n0)
/// panels in all.
pub fn permeable_box(center: [f64; 3], half: [f64; 3], n: [usize; 3]) -> Vec<Panel> {
    let mut out = Vec::new();
    for a in 0..3 {
        let (b, c) = ((a + 1) % 3, (a + 2) % 3);
        let (nb, nc) = (n[b].max(1), n[c].max(1));
        let (db, dc) = (2.0 * half[b] / nb as f64, 2.0 * half[c] / nc as f64);
        for side in [-1.0, 1.0] {
            for jb in 0..nb {
                for jc in 0..nc {
                    let mut p = center;
                    p[a] += side * half[a];
                    p[b] += -half[b] + (jb as f64 + 0.5) * db;
                    p[c] += -half[c] + (jc as f64 + 0.5) * dc;
                    let mut nv = [0.0; 3];
                    nv[a] = side;
                    out.push(Panel { centroid: p, normal: nv, area: db * dc });
                }
            }
        }
    }
    out
}

/// Closed cylinder around `center`, axis `axis` (any length, normalised here), `radius`,
/// `length`: `n_theta` x `n_axial` side panels and `n_theta` x `n_rings` panels on each end
/// cap (annular sectors, centroid at the sector's area centroid). Side panels sit on the true
/// surface with the true area (midpoint rule).
pub fn permeable_cylinder(center: [f64; 3], axis: [f64; 3], radius: f64, length: f64, n_theta: usize, n_axial: usize, n_rings: usize) -> Vec<Panel> {
    permeable_cylinder_caps(center, axis, radius, length, n_theta, n_axial, n_rings, [true, true])
}

/// As [`permeable_cylinder`], with each end cap kept or left open: `caps[0]` is the cap on
/// the `-axis` side, `caps[1]` the one on the `+axis` side. An open end lets a jet or a wake
/// leave the surface without crossing it: the turbulent flux of a wake through a cap is not
/// sound but FW-H counts it as such (the end-cap problem of permeable surfaces), so the cap a
/// wake leaves through is the one to open, with the side long enough that the rays to the
/// observers cross the side.
#[allow(clippy::too_many_arguments)]
pub fn permeable_cylinder_caps(center: [f64; 3], axis: [f64; 3], radius: f64, length: f64, n_theta: usize, n_axial: usize, n_rings: usize, caps: [bool; 2]) -> Vec<Panel> {
    let ez = scale(axis, 1.0 / norm(axis));
    let trial = if ez[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let ex = {
        let v = sub(trial, scale(ez, dot(trial, ez)));
        scale(v, 1.0 / norm(v))
    };
    let ey = cross(ez, ex);
    let (nt, na, nr) = (n_theta.max(3), n_axial.max(1), n_rings.max(1));
    let dth = 2.0 * PI / nt as f64;
    let dz = length / na as f64;
    let mut out = Vec::new();
    let radial = |th: f64| add(scale(ex, th.cos()), scale(ey, th.sin()));
    for it in 0..nt {
        let th = (it as f64 + 0.5) * dth;
        let er = radial(th);
        for ia in 0..na {
            let z = -0.5 * length + (ia as f64 + 0.5) * dz;
            let p = add(center, add(scale(er, radius), scale(ez, z)));
            out.push(Panel { centroid: p, normal: er, area: radius * dth * dz });
        }
        // End caps: rings of equal radial width.
        let dr = radius / nr as f64;
        let sinc = (0.5 * dth).sin() / (0.5 * dth);
        for ir in 0..nr {
            let (r1, r2) = (ir as f64 * dr, (ir + 1) as f64 * dr);
            let area = 0.5 * (r2 * r2 - r1 * r1) * dth;
            let rc = 2.0 / 3.0 * (r2.powi(3) - r1.powi(3)) / (r2 * r2 - r1 * r1) * sinc;
            for (side, keep) in [(-1.0, caps[0]), (1.0, caps[1])] {
                if !keep {
                    continue;
                }
                let p = add(center, add(scale(er, rc), scale(ez, side * 0.5 * length)));
                out.push(Panel { centroid: p, normal: scale(ez, side), area });
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------------
// FW-H.

/// Where an observer is fixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// Fixed in the body frame (wind tunnel, or carried with the body in flight).
    Body,
    /// Fixed in the still medium (ground microphone); coincides with the body frame at t = 0.
    Medium,
}

#[derive(Clone, Copy, Debug)]
pub struct Observer {
    pub position: [f64; 3],
    pub frame: Frame,
}

impl Observer {
    pub fn body(position: [f64; 3]) -> Observer {
        Observer { position, frame: Frame::Body }
    }
    pub fn medium(position: [f64; 3]) -> Observer {
        Observer { position, frame: Frame::Medium }
    }
}

/// Acoustic pressure at one observer on a uniform reception-time grid t_j = t0 + j dt.
#[derive(Clone, Debug)]
pub struct Signal {
    pub t0: f64,
    pub dt: f64,
    /// Thickness (monopole) part, Pa.
    pub thickness: Vec<f64>,
    /// Loading (dipole) part, Pa.
    pub loading: Vec<f64>,
}

impl Signal {
    pub fn total(&self) -> Vec<f64> {
        self.thickness.iter().zip(&self.loading).map(|(a, b)| a + b).collect()
    }
    pub fn times(&self) -> Vec<f64> {
        (0..self.thickness.len()).map(|j| self.t0 + j as f64 * self.dt).collect()
    }
    /// Sample rate, Hz.
    pub fn fs(&self) -> f64 {
        1.0 / self.dt
    }
}

/// Medium-frame kinematics of one panel at one source sample.
#[derive(Clone, Copy, Default)]
struct Kin {
    y: [f64; 3],
    n: [f64; 3],
    v: [f64; 3],
    a: [f64; 3],
}

/// Reception of a signal emitted at (y, tau) by an observer at x0 + vo t (medium frame):
/// |x0 + vo t - y| = c (t - tau), solved exactly. Returns (t, r vector, r).
fn receive(x0: [f64; 3], vo: [f64; 3], y: [f64; 3], tau: f64, c: f64) -> (f64, [f64; 3], f64) {
    let d = sub(add(x0, scale(vo, tau)), y);
    let dv = dot(d, vo);
    let a = c * c - dot(vo, vo);
    let s = (dv + (dv * dv + a * dot(d, d)).sqrt()) / a;
    (tau + s, add(d, scale(vo, s)), c * s)
}

/// Fourth-order central first derivative at k of a uniformly sampled series.
fn d1<T: Copy>(f: &[T], k: usize, h: f64, get: impl Fn(T) -> f64) -> f64 {
    (get(f[k - 2]) - 8.0 * get(f[k - 1]) + 8.0 * get(f[k + 1]) - get(f[k + 2])) / (12.0 * h)
}

impl Surface {
    /// Extra end samples lost to the motion stencils.
    fn motion_margin(&self) -> usize {
        if matches!(self.motion, Motion::Poses(_)) { 2 } else { 0 }
    }

    fn check(&self, medium: &Medium) -> Result<(), String> {
        let np = self.panels.len();
        if np == 0 {
            return Err("surface has no panels".into());
        }
        if [self.dt, medium.c0, medium.rho0].iter().any(|v| v.is_nan() || *v <= 0.0) {
            return Err("dt, c0 and rho0 must be positive".into());
        }
        if norm(medium.flight) >= medium.c0 {
            return Err("flight speed must be subsonic".into());
        }
        if !self.p.len().is_multiple_of(np) {
            return Err("pressure array is not a whole number of samples".into());
        }
        let n = self.steps();
        if self.kind == Kind::Permeable && (self.rho.len() != n * np || self.u.len() != n * np) {
            return Err("permeable surface needs rho, u and p for every panel and sample".into());
        }
        match &self.motion {
            Motion::Poses(p) if p.len() < n => return Err(format!("{} poses for {} samples", p.len(), n)),
            Motion::Spin { axis, .. } if norm(*axis) == 0.0 => return Err("spin axis is zero".into()),
            _ => {}
        }
        if n < 12 + 2 * self.motion_margin() {
            return Err(format!("{n} source samples is too few (need at least {})", 12 + 2 * self.motion_margin()));
        }
        Ok(())
    }

    /// Medium-frame position of panel i at sample k (no derivatives).
    fn position_medium(&self, i: usize, k: usize, medium: &Medium) -> [f64; 3] {
        add(self.panel_at(i, k).0, scale(medium.flight, self.time(k)))
    }

    /// Medium-frame kinematics of panel i at every sample. With sampled poses, v and a are
    /// valid on 2..n-3 only.
    fn kinematics(&self, i: usize, medium: &Medium) -> Vec<Kin> {
        let n = self.steps();
        let vf = medium.flight;
        let mut out = vec![Kin::default(); n];
        match &self.motion {
            Motion::Fixed => {
                for (k, o) in out.iter_mut().enumerate() {
                    *o = Kin { y: add(self.panels[i].centroid, scale(vf, self.time(k))), n: self.panels[i].normal, v: vf, a: [0.0; 3] };
                }
            }
            Motion::Spin { origin, axis, omega, .. } => {
                let w = scale(*axis, omega / norm(*axis));
                for (k, o) in out.iter_mut().enumerate() {
                    let (y, nv) = self.panel_at(i, k);
                    let v = cross(w, sub(y, *origin));
                    let a = cross(w, v);
                    *o = Kin { y: add(y, scale(vf, self.time(k))), n: nv, v: add(v, vf), a };
                }
            }
            Motion::Poses(_) => {
                let ys: Vec<[f64; 3]> = (0..n).map(|k| self.panel_at(i, k).0).collect();
                let h = self.dt;
                for k in 0..n {
                    let (y, nv) = self.panel_at(i, k);
                    let (mut v, mut a) = ([0.0; 3], [0.0; 3]);
                    if k >= 2 && k + 2 < n {
                        for c in 0..3 {
                            v[c] = d1(&ys, k, h, |p| p[c]);
                            a[c] = (-ys[k - 2][c] + 16.0 * ys[k - 1][c] - 30.0 * ys[k][c] + 16.0 * ys[k + 1][c] - ys[k + 2][c]) / (12.0 * h * h);
                        }
                    }
                    out[k] = Kin { y: add(y, scale(vf, self.time(k))), n: nv, v: add(v, vf), a };
                }
            }
        }
        out
    }

    /// Source strengths Q (kg/(m^2 s)) and L (Pa) of panel i at every sample, per unit area.
    fn strengths(&self, i: usize, kin: &[Kin], medium: &Medium) -> (Vec<f64>, Vec<[f64; 3]>) {
        let np = self.panels.len();
        let n = kin.len();
        let mut q = vec![0.0; n];
        let mut l = vec![[0.0; 3]; n];
        for k in 0..n {
            let kn = &kin[k];
            let idx = k * np + i;
            let pp = self.p[idx] - medium.p0;
            let vn = dot(kn.v, kn.n);
            match self.kind {
                Kind::Solid => {
                    q[k] = medium.rho0 * vn;
                    l[k] = scale(kn.n, pp);
                }
                Kind::Permeable => {
                    let rho = self.rho[idx];
                    let um = add(self.u[idx], medium.flight);
                    let rel = dot(um, kn.n) - vn;
                    q[k] = medium.rho0 * vn + rho * rel;
                    l[k] = add(scale(kn.n, pp), scale(um, rho * rel));
                }
            }
        }
        (q, l)
    }
}

/// Four-point Lagrange interpolation at t through (ts[k-1..k+2], vs[k-1..k+2]).
fn lagrange4(ts: &[f64], vs: &[f64], k: usize, t: f64) -> f64 {
    let mut s = 0.0;
    for a in k - 1..=k + 2 {
        let mut w = 1.0;
        for b in k - 1..=k + 2 {
            if a != b {
                w *= (t - ts[b]) / (ts[a] - ts[b]);
            }
        }
        s += w * vs[a];
    }
    s
}

/// Acoustic pressure at each observer by FW-H formulation 1A (see the module doc).
///
/// `dt_obs` is the observer-grid spacing (default: the source spacing). The grid is aligned to
/// multiples of `dt_obs` and covers the reception interval every panel contributes to; for a
/// surface sampled over a duration D, it is about D minus the spread of propagation times
/// across the surface. Errors on bad input (no panels, too few samples, supersonic flight,
/// arrays of the wrong size, an empty observer window).
pub fn fwh(surface: &Surface, medium: &Medium, observers: &[Observer], dt_obs: Option<f64>) -> Result<Vec<Signal>, String> {
    surface.check(medium)?;
    let n = surface.steps();
    let np = surface.panels.len();
    let c = medium.c0;
    let e = surface.motion_margin();
    // Valid derivative range [lo, hi]; the cubic needs one more sample on each side.
    let (lo, hi) = (2 + e, n - 3 - e);
    let dto = dt_obs.unwrap_or(surface.dt);
    if dto.is_nan() || dto <= 0.0 {
        return Err("observer time step must be positive".into());
    }
    let obs_motion: Vec<([f64; 3], [f64; 3])> =
        observers.iter().map(|o| (o.position, if o.frame == Frame::Body { medium.flight } else { [0.0; 3] })).collect();

    // Pass 1: the observer window.
    let mut grids = Vec::with_capacity(observers.len());
    for &(x0, vo) in &obs_motion {
        let (mut first, mut last) = (f64::NEG_INFINITY, f64::INFINITY);
        for i in 0..np {
            let ta = receive(x0, vo, surface.position_medium(i, lo + 1, medium), surface.time(lo + 1), c).0;
            let tb = receive(x0, vo, surface.position_medium(i, hi - 1, medium), surface.time(hi - 1), c).0;
            first = first.max(ta);
            last = last.min(tb);
        }
        let j0 = (first / dto - 1e-9).ceil();
        let count = ((last - j0 * dto) / dto + 1e-9).floor() as i64 + 1;
        if count < 2 {
            return Err("observer window is empty: record a longer source time".into());
        }
        grids.push((j0 * dto, count as usize));
    }

    // Pass 2: panels in parallel, each scattered onto every observer grid.
    let zero = || grids.iter().map(|&(_, m)| (vec![0.0; m], vec![0.0; m])).collect::<Vec<_>>();
    let chunk = (np / (4 * rayon::current_num_threads().max(1))).max(1);
    let idx: Vec<usize> = (0..np).collect();
    let acc = idx
        .par_chunks(chunk)
        .map(|ids| {
            let mut acc = zero();
            let mut ts = vec![0.0; n];
            let mut vt = vec![0.0; n];
            let mut vl = vec![0.0; n];
            for &i in ids {
                let kin = surface.kinematics(i, medium);
                let (q, l) = surface.strengths(i, &kin, medium);
                let area = surface.panels[i].area / (4.0 * PI);
                for (o, &(x0, vo)) in obs_motion.iter().enumerate() {
                    for k in lo..=hi {
                        let kn = &kin[k];
                        let tau = surface.time(k);
                        let (t, rv, r) = receive(x0, vo, kn.y, tau, c);
                        let rh = scale(rv, 1.0 / r);
                        let m = scale(kn.v, 1.0 / c);
                        let mr = dot(m, rh);
                        let m2 = dot(m, m);
                        let mdot_r = dot(kn.a, rh) / c;
                        let om = 1.0 - mr;
                        let kinf = r * mdot_r + c * (mr - m2);
                        let qd = d1(&q, k, surface.dt, |x| x);
                        let ld = [d1(&l, k, surface.dt, |x| x[0]), d1(&l, k, surface.dt, |x| x[1]), d1(&l, k, surface.dt, |x| x[2])];
                        let lr = dot(l[k], rh);
                        let lm = dot(l[k], m);
                        ts[k] = t;
                        vt[k] = area * (qd / (r * om * om) + q[k] * kinf / (r * r * om * om * om));
                        vl[k] = area * (dot(ld, rh) / (c * r * om * om) + (lr - lm) / (r * r * om * om) + lr * kinf / (c * r * r * om * om * om));
                    }
                    let (t0g, m) = grids[o];
                    let (gt, gl) = &mut acc[o];
                    let mut k = lo + 1;
                    for j in 0..m {
                        let t = t0g + j as f64 * dto;
                        while k + 1 < hi && ts[k + 1] <= t {
                            k += 1;
                        }
                        gt[j] += lagrange4(&ts, &vt, k, t);
                        gl[j] += lagrange4(&ts, &vl, k, t);
                    }
                }
            }
            acc
        })
        .reduce(zero, |mut a, b| {
            for (x, y) in a.iter_mut().zip(b) {
                for (p, q) in x.0.iter_mut().zip(y.0) {
                    *p += q;
                }
                for (p, q) in x.1.iter_mut().zip(y.1) {
                    *p += q;
                }
            }
            a
        });
    Ok(acc
        .into_iter()
        .zip(&grids)
        .map(|((thickness, loading), &(t0, _))| Signal { t0, dt: dto, thickness, loading })
        .collect())
}

// ------------------------------------------------------------------------------------------
// FFT.

fn fft_pow2(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2;
    while len <= n {
        let ang = sign * 2.0 * PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (ang * k as f64).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (xr, xi) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
            }
        }
        len <<= 1;
    }
}

/// Forward discrete Fourier transform in place, X_k = sum_n x_n exp(-2 pi i k n / N), any N:
/// iterative radix 2 for powers of two, Bluestein's chirp z-transform otherwise (Bluestein
/// 1970), O(N log N) either way.
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    assert_eq!(n, im.len());
    if n <= 1 {
        return;
    }
    if n.is_power_of_two() {
        fft_pow2(re, im, false);
        return;
    }
    let m = (2 * n - 1).next_power_of_two();
    // Chirp w_k = exp(-i pi k^2 / n), k^2 taken mod 2n to keep the angle exact.
    let chirp: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            let kk = (k as u128 * k as u128 % (2 * n as u128)) as f64;
            let (s, c) = (-PI * kk / n as f64).sin_cos();
            (c, s)
        })
        .collect();
    let (mut ar, mut ai) = (vec![0.0; m], vec![0.0; m]);
    let (mut br, mut bi) = (vec![0.0; m], vec![0.0; m]);
    for k in 0..n {
        let (c, s) = chirp[k];
        ar[k] = re[k] * c - im[k] * s;
        ai[k] = re[k] * s + im[k] * c;
        br[k] = c;
        bi[k] = -s;
        if k > 0 {
            br[m - k] = c;
            bi[m - k] = -s;
        }
    }
    fft_pow2(&mut ar, &mut ai, false);
    fft_pow2(&mut br, &mut bi, false);
    for k in 0..m {
        let (x, y) = (ar[k] * br[k] - ai[k] * bi[k], ar[k] * bi[k] + ai[k] * br[k]);
        ar[k] = x;
        ai[k] = y;
    }
    fft_pow2(&mut ar, &mut ai, true);
    for k in 0..n {
        let (c, s) = chirp[k];
        let (x, y) = (ar[k] / m as f64, ai[k] / m as f64);
        re[k] = x * c - y * s;
        im[k] = x * s + y * c;
    }
}

// ------------------------------------------------------------------------------------------
// Spectra and levels.

/// SPL in dB re 20 uPa of an rms pressure (minus infinity for zero).
pub fn spl(p_rms: f64) -> f64 {
    20.0 * (p_rms / P_REF).log10()
}

/// Level in dB re (20 uPa)^2 of a mean-square pressure.
pub fn level(p2: f64) -> f64 {
    10.0 * (p2 / (P_REF * P_REF)).log10()
}

/// Overall sound pressure level of a pressure history, its mean removed: 10 log10(<p'^2> / p_ref^2).
pub fn oaspl(p: &[f64]) -> f64 {
    let n = p.len().max(1) as f64;
    let mean = p.iter().sum::<f64>() / n;
    level(p.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n)
}

/// One-sided power spectral density, Pa^2/Hz, at f_k = k df, k = 0..=nseg/2.
#[derive(Clone, Debug)]
pub struct Psd {
    pub df: f64,
    pub f: Vec<f64>,
    pub psd: Vec<f64>,
}

impl Psd {
    /// Mean-square pressure, the integral of the PSD.
    pub fn mean_square(&self) -> f64 {
        self.psd.iter().sum::<f64>() * self.df
    }
    /// Narrowband spectrum: the level of each bin, 10 log10(PSD df / p_ref^2), dB.
    pub fn narrowband(&self) -> Vec<(f64, f64)> {
        self.f.iter().zip(&self.psd).map(|(&f, &p)| (f, level(p * self.df))).collect()
    }
}

/// Welch's averaged periodogram (Welch 1967) with a periodic Hann window
/// w_n = 0.5 - 0.5 cos(2 pi n / N), segments of `nseg` samples (any length; clipped to the
/// signal length) overlapping by `overlap` (0.5 is usual), the mean removed per segment.
/// P_k = c |X_k|^2 / (fs sum w^2), averaged over segments, with c = 2 except at DC and Nyquist
/// (c = 1), so that sum_k P_k df is the mean-square pressure.
pub fn welch(x: &[f64], fs: f64, nseg: usize, overlap: f64) -> Psd {
    let nseg = nseg.min(x.len()).max(2);
    let step = (((1.0 - overlap.clamp(0.0, 0.95)) * nseg as f64).round() as usize).max(1);
    let w: Vec<f64> = (0..nseg).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / nseg as f64).cos()).collect();
    let s2: f64 = w.iter().map(|v| v * v).sum();
    let nb = nseg / 2 + 1;
    let mut acc = vec![0.0; nb];
    let mut count = 0;
    let mut start = 0;
    while start + nseg <= x.len() {
        let seg = &x[start..start + nseg];
        let mean = seg.iter().sum::<f64>() / nseg as f64;
        let mut re: Vec<f64> = seg.iter().zip(&w).map(|(v, w)| (v - mean) * w).collect();
        let mut im = vec![0.0; nseg];
        fft(&mut re, &mut im);
        for k in 0..nb {
            let c = if k == 0 || (nseg.is_multiple_of(2) && k == nseg / 2) { 1.0 } else { 2.0 };
            acc[k] += c * (re[k] * re[k] + im[k] * im[k]) / (fs * s2);
        }
        count += 1;
        start += step;
    }
    let df = fs / nseg as f64;
    Psd { df, f: (0..nb).map(|k| k as f64 * df).collect(), psd: acc.into_iter().map(|v| v / count.max(1) as f64).collect() }
}

/// Nominal third-octave centres from 10 Hz (band index -20) to 20 kHz (index 13), IEC 61260-1.
pub const THIRD_OCTAVE_NOMINAL: [f64; 34] = [
    10.0, 12.5, 16.0, 20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0,
    1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0, 10000.0, 12500.0, 16000.0, 20000.0,
];

/// One third-octave band.
#[derive(Clone, Copy, Debug)]
pub struct Band {
    pub nominal: f64,
    /// Exact base-ten centre 1000 10^(k/10) Hz.
    pub centre: f64,
    pub lower: f64,
    pub upper: f64,
    /// Mean-square pressure in the band, Pa^2.
    pub power: f64,
    /// Band level, dB re 20 uPa.
    pub level: f64,
}

/// How a third-octave band weights the spectrum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandFilter {
    /// Brick wall between the band edges: each PSD bin counts as a rectangle of width df
    /// centred on its frequency, split between bands by overlap. Bands add up to the total.
    Ideal,
    /// Third-order Butterworth band-pass power response (the usual analogue realisation of an
    /// IEC 61260-1 class 1 third-octave filter): |H|^2 = 1 / (1 + (Q (f / f_c - f_c / f))^6),
    /// Q = 1 / (10^(1/20) - 10^(-1/20)) = 4.318. A 1 kHz tone reads -18.2 dB in the 800 Hz and
    /// 1.25 kHz bands. ISO 532-1 levels are meant to come from such real filters.
    Butterworth,
}

/// Third-octave bands with index k in `k_lo..=k_hi` (k = 0 is 1 kHz, -20 is 10 Hz, 13 is
/// 20 kHz), by integrating the PSD over each band (IEC 61260-1:2014 base-ten centres
/// f_c = 1000 10^(k/10), edges f_c 10^(+-1/20)) with the given filter shape.
pub fn third_octaves(psd: &Psd, k_lo: i32, k_hi: i32, filter: BandFilter) -> Vec<Band> {
    let (k_lo, k_hi) = (k_lo.max(-20), k_hi.min(13));
    (k_lo..=k_hi)
        .map(|k| {
            let centre = 1000.0 * 10f64.powf(k as f64 / 10.0);
            let (lower, upper) = (centre * 10f64.powf(-0.05), centre * 10f64.powf(0.05));
            let mut power = 0.0;
            let q = 1.0 / (10f64.powf(0.05) - 10f64.powf(-0.05));
            for (i, &p) in psd.psd.iter().enumerate() {
                match filter {
                    BandFilter::Ideal => {
                        let (a, b) = ((i as f64 - 0.5) * psd.df, (i as f64 + 0.5) * psd.df);
                        let ov = b.min(upper) - a.max(lower).max(0.0);
                        if ov > 0.0 {
                            power += p * ov;
                        }
                    }
                    BandFilter::Butterworth => {
                        let f = psd.f[i];
                        if f > 0.0 {
                            let x = q * (f / centre - centre / f);
                            power += p * psd.df / (1.0 + x.powi(6));
                        }
                    }
                }
            }
            Band { nominal: THIRD_OCTAVE_NOMINAL[(k + 20) as usize], centre, lower, upper, power, level: level(power) }
        })
        .collect()
}

/// A-weighting in dB (IEC 61672-1:2013, eqs. E.1 and E.6):
/// A(f) = 20 log10(f4^2 f^4 / ((f^2 + f1^2) sqrt((f^2 + f2^2)(f^2 + f3^2)) (f^2 + f4^2))) + 2.00,
/// f1 = 20.598997, f2 = 107.65265, f3 = 737.86223, f4 = 12194.217 Hz.
pub fn a_weight(f: f64) -> f64 {
    let f2 = f * f;
    let (f1, f2c, f3, f4) = (20.598_997f64, 107.652_65f64, 737.862_23f64, 12_194.217f64);
    let ra = f4 * f4 * f2 * f2 / ((f2 + f1 * f1) * ((f2 + f2c * f2c) * (f2 + f3 * f3)).sqrt() * (f2 + f4 * f4));
    20.0 * ra.log10() + 2.00
}

/// Overall A-weighted level of a set of bands, dB(A): 10 log10 sum 10^((L_b + A(f_c)) / 10).
pub fn overall_dba(bands: &[Band]) -> f64 {
    10.0 * bands.iter().map(|b| 10f64.powf((b.level + a_weight(b.centre)) / 10.0)).filter(|v| v.is_finite()).sum::<f64>().log10()
}

/// A fitted tone.
#[derive(Clone, Copy, Debug)]
pub struct Tone {
    pub f: f64,
    /// Peak amplitude A of A cos(2 pi f t + phase), Pa.
    pub amplitude: f64,
    /// Phase, rad, with t the absolute time of the samples.
    pub phase: f64,
    /// SPL of the tone, dB re 20 uPa (rms A / sqrt 2).
    pub spl: f64,
}

/// Least-squares fit of a constant plus a cosine and a sine at each frequency in `freqs` to
/// the samples x_j at t_j = t0 + j dt (normal equations, Gaussian elimination with partial
/// pivoting). Fitting all the significant harmonics together makes the result exact for a
/// signal made of those tones, whatever the record length (no window, no leakage). Use it for
/// the tonal peaks at given harmonics: `freqs` = m f0.
pub fn tones(x: &[f64], t0: f64, dt: f64, freqs: &[f64]) -> Vec<Tone> {
    let nb = 1 + 2 * freqs.len();
    let mut a = vec![vec![0.0; nb + 1]; nb];
    let mut basis = vec![0.0; nb];
    for (j, &v) in x.iter().enumerate() {
        let t = t0 + j as f64 * dt;
        basis[0] = 1.0;
        for (q, &f) in freqs.iter().enumerate() {
            let (s, c) = (2.0 * PI * f * t).sin_cos();
            basis[1 + 2 * q] = c;
            basis[2 + 2 * q] = s;
        }
        for r in 0..nb {
            for s in 0..nb {
                a[r][s] += basis[r] * basis[s];
            }
            a[r][nb] += basis[r] * v;
        }
    }
    let sol = solve(a);
    freqs
        .iter()
        .enumerate()
        .map(|(q, &f)| {
            let (ca, sb) = (sol[1 + 2 * q], sol[2 + 2 * q]);
            let amp = ca.hypot(sb);
            Tone { f, amplitude: amp, phase: (-sb).atan2(ca), spl: spl(amp / 2f64.sqrt()) }
        })
        .collect()
}

/// Solves the augmented system [A | b] in place.
fn solve(mut a: Vec<Vec<f64>>) -> Vec<f64> {
    let n = a.len();
    for col in 0..n {
        let piv = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs())).unwrap();
        a.swap(col, piv);
        let d = a[col][col];
        if d == 0.0 {
            continue;
        }
        for r in col + 1..n {
            let f = a[r][col] / d;
            if f != 0.0 {
                for c in col..=n {
                    a[r][c] -= f * a[col][c];
                }
            }
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let mut s = a[r][n];
        for c in r + 1..n {
            s -= a[r][c] * x[c];
        }
        x[r] = if a[r][r] != 0.0 { s / a[r][r] } else { 0.0 };
    }
    x
}

// ------------------------------------------------------------------------------------------
// Psychoacoustics.

/// Sound field for loudness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundField {
    Free,
    Diffuse,
}

/// Stationary loudness.
#[derive(Clone, Debug)]
pub struct Loudness {
    /// Total loudness N, sone.
    pub sone: f64,
    /// Loudness level, phon: 40 + 10 log2(N) for N >= 1, 40 (N + 0.0005)^0.35 below.
    pub phon: f64,
    /// Specific loudness N'(z), sone/Bark, at z = 0.1, 0.2, ..., 24.0 Bark.
    pub specific: Vec<f64>,
}

// ISO 532-1:2017 tables (method for stationary sounds, Zwicker), the same as DIN 45631:1991.
// RAP: third-octave level ranges for the low-frequency equal-loudness correction, dB.
const RAP: [f64; 8] = [45.0, 55.0, 65.0, 71.0, 80.0, 90.0, 100.0, 120.0];
// DLL: level reductions of the 11 lowest third octaves (25 to 250 Hz) per RAP range, dB.
const DLL: [[f64; 11]; 8] = [
    [-32.0, -24.0, -16.0, -10.0, -5.0, 0.0, -7.0, -3.0, 0.0, -2.0, 0.0],
    [-29.0, -22.0, -15.0, -10.0, -4.0, 0.0, -7.0, -2.0, 0.0, -2.0, 0.0],
    [-27.0, -19.0, -14.0, -9.0, -4.0, 0.0, -6.0, -2.0, 0.0, -2.0, 0.0],
    [-25.0, -17.0, -12.0, -9.0, -3.0, 0.0, -5.0, -2.0, 0.0, -2.0, 0.0],
    [-23.0, -16.0, -11.0, -7.0, -3.0, 0.0, -4.0, -1.0, 0.0, -1.0, 0.0],
    [-20.0, -14.0, -10.0, -6.0, -3.0, 0.0, -4.0, -1.0, 0.0, -1.0, 0.0],
    [-18.0, -12.0, -9.0, -6.0, -2.0, 0.0, -3.0, -1.0, 0.0, -1.0, 0.0],
    [-15.0, -10.0, -8.0, -4.0, -2.0, 0.0, -3.0, -1.0, 0.0, -1.0, 0.0],
];
// LTQ: critical-band level at the threshold in quiet, dB.
const LTQ: [f64; 20] = [30.0, 18.0, 12.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0];
// A0: transmission through the outer ear (free field), dB.
const A0: [f64; 20] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -0.5, -1.6, -3.2, -5.4, -5.6, -4.0, -1.5, 2.0, 5.0, 12.0];
// DDF: diffuse minus free field level, dB.
const DDF: [f64; 20] = [0.0, 0.0, 0.5, 0.9, 1.2, 1.6, 2.3, 2.8, 3.0, 2.0, 0.0, -1.4, -2.0, -1.9, -1.0, 0.5, 3.0, 4.0, 4.3, 4.0];
// DCB: third-octave to critical-band level adaptation, dB.
const DCB: [f64; 20] = [-0.25, -0.6, -0.8, -0.8, -0.5, 0.0, 0.5, 1.1, 1.5, 1.7, 1.8, 1.8, 1.7, 1.6, 1.4, 1.2, 0.8, 0.5, 0.0, -0.5];
// ZUP: upper limits of the approximated critical bands, Bark.
const ZUP: [f64; 21] = [0.9, 1.8, 2.8, 3.5, 4.4, 5.4, 6.6, 7.9, 9.2, 10.6, 12.3, 13.8, 15.2, 16.7, 18.1, 19.3, 20.6, 21.8, 22.7, 23.6, 24.0];
// RNS: specific loudness ranges for the upper slopes, sone/Bark.
const RNS: [f64; 18] = [21.5, 18.0, 15.1, 11.5, 9.0, 6.1, 4.4, 3.1, 2.13, 1.36, 0.82, 0.42, 0.30, 0.22, 0.15, 0.10, 0.035, 0.0];
// USL: steepness of the upper slopes, sone/Bark per Bark, per RNS range and critical band.
const USL: [[f64; 8]; 18] = [
    [13.0, 8.2, 6.3, 5.5, 5.5, 5.5, 5.5, 5.5],
    [9.0, 7.5, 6.0, 5.1, 4.5, 4.5, 4.5, 4.5],
    [7.8, 6.7, 5.6, 4.9, 4.4, 3.9, 3.9, 3.9],
    [6.2, 5.4, 4.6, 4.0, 3.5, 3.2, 3.2, 3.2],
    [4.5, 3.8, 3.6, 3.2, 2.9, 2.7, 2.7, 2.7],
    [3.7, 3.0, 2.8, 2.35, 2.2, 2.2, 2.2, 2.2],
    [2.9, 2.3, 2.1, 1.9, 1.8, 1.7, 1.7, 1.7],
    [2.4, 1.7, 1.5, 1.35, 1.3, 1.3, 1.3, 1.3],
    [1.95, 1.45, 1.3, 1.15, 1.1, 1.1, 1.1, 1.1],
    [1.5, 1.2, 0.94, 0.86, 0.82, 0.82, 0.82, 0.82],
    [0.72, 0.67, 0.64, 0.63, 0.62, 0.62, 0.62, 0.62],
    [0.59, 0.53, 0.51, 0.50, 0.42, 0.42, 0.42, 0.42],
    [0.40, 0.33, 0.26, 0.24, 0.24, 0.22, 0.22, 0.22],
    [0.27, 0.21, 0.20, 0.18, 0.17, 0.17, 0.17, 0.17],
    [0.16, 0.15, 0.14, 0.12, 0.11, 0.11, 0.11, 0.11],
    [0.12, 0.11, 0.10, 0.08, 0.08, 0.08, 0.08, 0.08],
    [0.09, 0.08, 0.07, 0.06, 0.06, 0.06, 0.06, 0.05],
    [0.06, 0.05, 0.03, 0.02, 0.02, 0.02, 0.02, 0.02],
];

/// The 28 third-octave levels ISO 532-1 takes (25 Hz to 12.5 kHz, band indices -16..=11), from
/// a PSD through Butterworth bands ([`BandFilter::Butterworth`]). Bands above the Nyquist
/// frequency read minus infinity (no energy).
pub fn loudness_bands(psd: &Psd) -> [f64; 28] {
    let b = third_octaves(psd, -16, 11, BandFilter::Butterworth);
    let mut out = [f64::NEG_INFINITY; 28];
    for (o, band) in out.iter_mut().zip(&b) {
        *o = band.level;
    }
    out
}

/// Zwicker loudness of a stationary sound from its 28 third-octave levels (25 Hz to 12.5 kHz,
/// dB re 20 uPa), ISO 532-1:2017 section 5 (identical to DIN 45631:1991 and ISO 532 B; the
/// program of Zwicker, Fastl, Widmann, Kurakata, Kuwano and Namba, J. Acoust. Soc. Jpn. (E) 12
/// (1991) 39-42). Steps:
///
/// 1. Bands 25 to 250 Hz are lowered by DLL according to their level range RAP (equal-loudness
///    contours) and pooled into the first three critical bands (25 to 80, 100 to 160, 200 and
///    250 Hz) by adding intensities.
/// 2. Each of the 20 critical-band levels LE gets the outer-ear transmission (minus A0), the
///    diffuse-field term DDF if asked, and if above the threshold LTQ the core loudness
///    N_c = 0.0635 10^(0.025 LTQ) ((1 - s + s 10^((LE - DCB - LTQ) / 10))^0.25 - 1), s = 0.25.
///    The lowest band is multiplied by min(1, 0.4 + 0.32 N_c^0.2).
/// 3. Upper slopes (masking towards higher Bark) of steepness USL, chosen by the specific
///    loudness range RNS and the band, spread each core loudness above its band; the total is
///    the integral of the resulting pattern N'(z) over 0 to 24 Bark.
///
/// No rounding is applied to N (the standard's program rounds to 3 digits). The input levels
/// are meant to come from real third-octave filters: a 1 kHz 40 dB tone entered as a single
/// band (all other bands silent) gives 0.927 sone, the same tone through Butterworth bands
/// ([`loudness_bands`]) about 1.0 sone, because the skirts put it at -18 dB into the 800 Hz
/// band, which the upper slopes do not mask.
pub fn loudness_iso532_1(levels: &[f64; 28], field: SoundField) -> Loudness {
    // Step 1: low-frequency correction and the first three critical bands.
    let mut ti = [0.0; 11];
    for i in 0..11 {
        let mut j = 0;
        while j < 7 && levels[i] > RAP[j] - DLL[j][i] {
            j += 1;
        }
        ti[i] = 10f64.powf((levels[i] + DLL[j][i]) / 10.0);
    }
    let gi = [ti[0..6].iter().sum::<f64>(), ti[6..9].iter().sum::<f64>(), ti[9..11].iter().sum::<f64>()];
    // Step 2: core loudness per critical band.
    let mut nm = [0.0; 21];
    for i in 0..20 {
        let mut le = if i < 3 { 10.0 * gi[i].log10() } else { levels[i + 8] };
        le -= A0[i];
        if field == SoundField::Diffuse {
            le += DDF[i];
        }
        if le > LTQ[i] {
            le -= DCB[i];
            let s = 0.25;
            let mp1 = 0.0635 * 10f64.powf(0.025 * LTQ[i]);
            let mp2 = (1.0 - s + s * 10f64.powf((le - LTQ[i]) / 10.0)).powf(0.25) - 1.0;
            nm[i] = (mp1 * mp2).max(0.0);
        }
    }
    let korry = (0.4 + 0.32 * nm[0].powf(0.2)).min(1.0);
    nm[0] *= korry;
    // Step 3: slopes. Segments (z1, z2, n1, n2) of the piecewise linear pattern.
    let mut segs: Vec<(f64, f64, f64, f64, bool)> = Vec::new();
    let (mut total, mut z1, mut n1) = (0.0, 0.0, 0.0);
    let mut j = 0usize;
    for i in 0..21 {
        let zup = ZUP[i] + 0.0001;
        let ig = i.saturating_sub(1).min(7);
        loop {
            let (z2, n2, flat);
            if n1 <= nm[i] {
                if n1 < nm[i] {
                    j = 0;
                    while j < 17 && RNS[j] > nm[i] {
                        j += 1;
                    }
                }
                z2 = zup;
                n2 = nm[i];
                total += n2 * (z2 - z1);
                flat = true;
            } else {
                let mut nn = RNS[j].max(nm[i]);
                let usl = USL[j][ig];
                let mut dz = (n1 - nn) / usl;
                let mut zz = z1 + dz;
                if zz > zup {
                    zz = zup;
                    dz = zz - z1;
                    nn = n1 - dz * usl;
                }
                total += dz * (n1 + nn) / 2.0;
                z2 = zz;
                n2 = nn;
                flat = false;
            }
            segs.push((z1, z2, n1, n2, flat));
            while j < 17 && n2 <= RNS[j] {
                j += 1;
            }
            z1 = z2;
            n1 = n2;
            if z1 >= zup {
                break;
            }
        }
    }
    let total = total.max(0.0);
    // Pattern on the 0.1 Bark grid: a flat (unmasked) segment carries its core loudness, a
    // slope runs linearly from n1 to n2.
    let mut specific = vec![0.0; 240];
    let mut s = 0;
    for (k, v) in specific.iter_mut().enumerate() {
        let z = 0.1 * (k + 1) as f64;
        while s + 1 < segs.len() && segs[s].1 < z {
            s += 1;
        }
        let (za, zb, na, nb, flat) = segs[s];
        *v = if flat || zb <= za { nb } else { na + (nb - na) * ((z - za) / (zb - za)).clamp(0.0, 1.0) };
    }
    let phon = if total >= 1.0 { 40.0 + 10.0 * total.log2() } else { (40.0 * (total + 0.0005).powf(0.35)).max(3.0) };
    Loudness { sone: total, phon, specific }
}

/// Sharpness after DIN 45692:2009, acum:
/// S = 0.11 int N'(z) g(z) z dz / int N'(z) dz, g(z) = 1 for z <= 15.8 Bark and
/// g(z) = 0.15 exp(0.42 (z - 15.8)) + 0.85 above, over the 0.1 Bark pattern of the loudness.
/// The constant 0.11 makes a critical-band-wide noise at 1 kHz, 60 dB, about 1 acum.
pub fn sharpness_din45692(l: &Loudness) -> f64 {
    let (mut num, mut den) = (0.0, 0.0);
    for (k, &n) in l.specific.iter().enumerate() {
        let z = 0.1 * (k + 1) as f64;
        let g = if z <= 15.8 { 1.0 } else { 0.15 * (0.42 * (z - 15.8)).exp() + 0.85 };
        num += n * g * z;
        den += n;
    }
    if den > 0.0 { 0.11 * num / den } else { 0.0 }
}

/// Critical bandwidth (Zwicker and Terhardt 1980): 25 + 75 (1 + 1.4 (f / 1 kHz)^2)^0.69 Hz.
pub fn critical_bandwidth(f: f64) -> f64 {
    25.0 + 75.0 * (1.0 + 1.4 * (f / 1000.0).powi(2)).powf(0.69)
}

/// Threshold in quiet (Terhardt 1979), dB SPL, f in Hz:
/// 3.64 f_k^-0.8 - 6.5 exp(-0.6 (f_k - 3.3)^2) + 1e-3 f_k^4 with f_k = f / 1 kHz.
pub fn threshold_in_quiet(f: f64) -> f64 {
    let fk = f / 1000.0;
    3.64 * fk.powf(-0.8) - 6.5 * (-0.6 * (fk - 3.3).powi(2)).exp() + 1e-3 * fk.powi(4)
}

/// A tonal component found by [`tonality`].
#[derive(Clone, Copy, Debug)]
pub struct TonalComponent {
    pub f: f64,
    /// Level of the tone, dB.
    pub level: f64,
    /// Excess over the noise in its critical band, dB.
    pub excess: f64,
}

#[derive(Clone, Debug)]
pub struct Tonality {
    /// Tonality, tu (1 for a 1 kHz pure tone).
    pub value: f64,
    pub components: Vec<TonalComponent>,
}

/// A simple tonality in the manner of Aures (1985, Acustica 59, 130-141) with Terhardt's tone
/// picking (Terhardt, Stoll and Seewann 1982), on a Welch PSD with a Hann window:
///
/// - a tonal line is a local PSD maximum at least 7 dB above the mean of the bins 3 to 6 away
///   on each side, above the threshold in quiet; its power is the PSD summed over +-2 bins
///   (the Hann main lobe);
/// - its excess dL is its level minus the noise in its critical band (the mean PSD over one
///   critical bandwidth around it, the +-3 bins of the line excluded, times that bandwidth);
/// - per line w = w1 w2 w3 with w1 = 1 (lines have no bandwidth here),
///   w2 = (1 + 0.2 (f / 700 + 700 / f)^2)^-0.5 (frequency weighting),
///   w3 = 1 - exp(-dL / 15) (excess weighting);
/// - w_T = sqrt(sum w^2), w_Gr = 1 - N_noise / N, with N_noise the Zwicker loudness of the
///   spectrum with the tonal lines removed;
/// - T = (w_T / w2(1 kHz))^0.29 w_Gr^0.79, normalised so that a 1 kHz pure tone gives 1 tu.
///
/// The exponents are those of Aures. This is not the full Aures model (no partial masking
/// between tones, no bandwidth of tonal components); use it to rank designs, not as a
/// standard value.
pub fn tonality(psd: &Psd, field: SoundField) -> Tonality {
    let n = psd.psd.len();
    let p = &psd.psd;
    let mut comps = Vec::new();
    let mut removed = p.clone();
    let w2 = |f: f64| (1.0 + 0.2 * (f / 700.0 + 700.0 / f).powi(2)).powf(-0.5);
    for k in 7..n.saturating_sub(7) {
        let f = psd.f[k];
        if !(20.0..=20_000.0).contains(&f) || !(p[k] > p[k - 1] && p[k] >= p[k + 1]) {
            continue;
        }
        let side = (3..=6).map(|d| p[k - d] + p[k + d]).sum::<f64>() / 8.0;
        if p[k] < 5.0 * side {
            continue;
        }
        let power: f64 = p[k - 2..=k + 2].iter().sum::<f64>() * psd.df;
        let lt = level(power);
        if lt < threshold_in_quiet(f) {
            continue;
        }
        let half = 0.5 * critical_bandwidth(f);
        let (mut s, mut c) = (0.0, 0usize);
        for (j, &pj) in p.iter().enumerate() {
            if (psd.f[j] - f).abs() <= half && j.abs_diff(k) > 3 {
                s += pj;
                c += 1;
            }
        }
        let noise = if c > 0 { s / c as f64 * 2.0 * half } else { 0.0 };
        let excess = (lt - level(noise)).max(0.0);
        comps.push(TonalComponent { f, level: lt, excess: if excess.is_finite() { excess } else { 200.0 } });
        for r in removed[k - 2..=k + 2].iter_mut() {
            *r = 0.0;
        }
    }
    if comps.is_empty() {
        return Tonality { value: 0.0, components: comps };
    }
    let wt = comps.iter().map(|c| (w2(c.f) * (1.0 - (-c.excess / 15.0).exp())).powi(2)).sum::<f64>().sqrt();
    let n_all = loudness_iso532_1(&loudness_bands(psd), field).sone;
    let n_noise = loudness_iso532_1(&loudness_bands(&Psd { df: psd.df, f: psd.f.clone(), psd: removed }), field).sone;
    let wgr = if n_all > 0.0 { (1.0 - n_noise / n_all).clamp(0.0, 1.0) } else { 0.0 };
    Tonality { value: (wt / w2(1000.0)).powf(0.29) * wgr.powf(0.79), components: comps }
}

/// Psychoacoustic annoyance of Fastl and Zwicker (Psychoacoustics, 3rd ed., Springer 2007,
/// section 16.3; Widmann 1992):
/// PA = N5 (1 + sqrt(w_S^2 + w_FR^2)),
/// w_S = (S - 1.75) 0.25 log10(N5 + 10) for S > 1.75 acum, else 0,
/// w_FR = 2.18 / N5^0.4 (0.4 F + 0.6 R),
/// with N5 the loudness exceeded 5 % of the time (sone; the stationary loudness here), S the
/// sharpness (acum), F the fluctuation strength (vacil) and R the roughness (asper). F and R
/// are not computed by this module; pass 0 for a steady sound.
pub fn psychoacoustic_annoyance(n5: f64, s: f64, f: f64, r: f64) -> f64 {
    if n5 <= 0.0 {
        return 0.0;
    }
    let ws = if s > 1.75 { (s - 1.75) * 0.25 * (n5 + 10.0).log10() } else { 0.0 };
    let wfr = 2.18 / n5.powf(0.4) * (0.4 * f + 0.6 * r);
    n5 * (1.0 + (ws * ws + wfr * wfr).sqrt())
}

/// All the metrics of a pressure history at once.
#[derive(Clone, Debug)]
pub struct Psycho {
    pub oaspl: f64,
    pub dba: f64,
    pub loudness: Loudness,
    pub sharpness: f64,
    pub tonality: Tonality,
    /// Fastl and Zwicker annoyance with F = R = 0.
    pub annoyance: f64,
}

/// OASPL, dB(A), loudness, sharpness, tonality and annoyance of a pressure history sampled at
/// `fs`, from one Welch PSD with segments of about 0.5 s (df about 2 Hz), half overlapping.
/// The loudness is stationary (ISO 532-1 section 5), so N5 = N.
pub fn psychoacoustics(p: &[f64], fs: f64, field: SoundField) -> Psycho {
    let nseg = ((0.5 * fs) as usize).max(16).min(p.len());
    let psd = welch(p, fs, nseg, 0.5);
    let bands = third_octaves(&psd, -20, 13, BandFilter::Ideal);
    let loudness = loudness_iso532_1(&loudness_bands(&psd), field);
    let sharpness = sharpness_din45692(&loudness);
    let tonality = tonality(&psd, field);
    let annoyance = psychoacoustic_annoyance(loudness.sone, sharpness, 0.0, 0.0);
    Psycho { oaspl: oaspl(p), dba: overall_dba(&bands), loudness, sharpness, tonality, annoyance }
}
