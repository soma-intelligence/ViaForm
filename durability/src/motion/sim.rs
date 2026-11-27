//! Multibody dynamics in absolute (Cartesian) coordinates with Lagrange multipliers.
//!
//! Each body carries its centre of mass `r`, orientation quaternion `q`, velocity `v` and world
//! angular velocity `ω`. Joints and motors are constraint rows `Φ(q, t) = 0`. The equations of
//! motion (index 1, Baumgarte stabilised) are, with `M = diag(m I, I_world)`:
//!
//! ```text
//! M a + Jᵀ λ = Q                         Q = [m g, -ω × I ω]
//! J a = -J̇ v + f''(t) - 2α Φ' - β² Φ      (f: motor laws)
//! ```
//!
//! solved through the Schur complement `J M⁻¹ Jᵀ λ = J M⁻¹ Q - rhs` (redundant joints, such
//! as a planar loop built from pivots only, are handled by a regularised solve that returns the
//! minimum-norm multipliers). The state is advanced by the implicit trapezoidal rule, Newton
//! iterations on a finite-difference Jacobian. Quaternions are renormalised after each step.
//!
//! The force a joint applies to body `b` is `-J_bᵀ λ` over the joint's rows; motor effort is
//! `-λ` of its driving row (torque N m about the axis, or force N along it).

use serde::{Deserialize, Serialize};

use super::model::{GROUND, JointKind, Law, Mechanism, MotionOptions};
use crate::fatigue::history::{LoadHistory, WrenchSeries};
use crate::linalg::{M3, Mat, Quat, V3, add, cross, dot, mat_mul, mat_t_vec, mat_vec, norm, perp_pair, quat_mul, quat_normalize, quat_to_mat, scale, solve, solve_psd, sub, transpose, unit};

const NS: usize = 13;

#[derive(Clone, Debug)]
struct BodyC {
    name: String,
    mass: f64,
    ib: M3,
}

#[derive(Clone, Debug)]
struct JointC {
    name: String,
    kind: JointKind,
    a: Option<usize>,
    b: Option<usize>,
    s_a: V3,
    s_b: V3,
    /// Joint frame `(u, v, k)` in A and in B (body coordinates).
    fa: [V3; 3],
    fb: [V3; 3],
    rows: (usize, usize),
}

#[derive(Clone, Debug)]
struct MotorC {
    name: String,
    joint: usize,
    law: Law,
    row: usize,
}

/// The compiled mechanism.
#[derive(Clone, Debug)]
pub struct System {
    bodies: Vec<BodyC>,
    joints: Vec<JointC>,
    motors: Vec<MotorC>,
    gravity: V3,
    nc: usize,
    alpha: f64,
    beta: f64,
}

/// Pose and velocity of a body (or of the ground).
#[derive(Clone, Copy)]
struct Kin {
    r: V3,
    rot: M3,
    v: V3,
    w: V3,
}

const GROUND_KIN: Kin = Kin { r: [0.0; 3], rot: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], v: [0.0; 3], w: [0.0; 3] };

fn kin_of(y: &[f64], b: Option<usize>) -> Kin {
    match b {
        None => GROUND_KIN,
        Some(i) => {
            let s = &y[NS * i..NS * i + NS];
            Kin { r: [s[0], s[1], s[2]], rot: quat_to_mat([s[3], s[4], s[5], s[6]]), v: [s[7], s[8], s[9]], w: [s[10], s[11], s[12]] }
        }
    }
}

fn wxwx(w: V3, s: V3) -> V3 {
    cross(w, cross(w, s))
}

/// Constraint rows at a state.
struct Rows {
    phi: Vec<f64>,
    jac: Mat,
    /// `J̇ v` terms (accelerations the rows produce with zero `a`).
    quad: Vec<f64>,
    /// Motor law first and second derivatives on their rows.
    fd: Vec<f64>,
    fdd: Vec<f64>,
}

impl Rows {
    fn put(&mut self, row: usize, body: Option<usize>, lin: V3, ang: V3) {
        if let Some(b) = body {
            for i in 0..3 {
                self.jac.add(row, 6 * b + i, lin[i]);
                self.jac.add(row, 6 * b + 3 + i, ang[i]);
            }
        }
    }
}

/// Unwrapped motor coordinates (revolute angles keep counting turns).
#[derive(Clone, Debug, Default)]
pub struct MotorRefs {
    raw: Vec<f64>,
    total: Vec<f64>,
}

fn wrap(a: f64) -> f64 {
    let tau = 2.0 * std::f64::consts::PI;
    a - tau * (a / tau).round()
}

impl System {
    pub fn new(m: &Mechanism, opt: &MotionOptions) -> Result<(System, Vec<f64>, Vec<String>), String> {
        let mut warnings = Vec::new();
        if m.bodies.is_empty() {
            return Err("mechanism: no body".into());
        }
        let mut bodies = Vec::new();
        let mut y = vec![0.0; NS * m.bodies.len()];
        for (i, b) in m.bodies.iter().enumerate() {
            if b.name == GROUND || m.bodies[..i].iter().any(|o| o.name == b.name) {
                return Err(format!("body name `{}` is reserved or repeated", b.name));
            }
            if b.mass.is_nan() || b.mass <= 0.0 {
                return Err(format!("body `{}`: mass must be > 0", b.name));
            }
            let ib = match b.inertia.as_slice() {
                [x, yy, z] => [[*x, 0.0, 0.0], [0.0, *yy, 0.0], [0.0, 0.0, *z]],
                [x, yy, z, xy, yz, zx] => [[*x, *xy, *zx], [*xy, *yy, *yz], [*zx, *yz, *z]],
                _ => return Err(format!("body `{}`: inertia needs 3 or 6 values", b.name)),
            };
            let det = ib[0][0] * (ib[1][1] * ib[2][2] - ib[1][2] * ib[2][1]) - ib[0][1] * (ib[1][0] * ib[2][2] - ib[1][2] * ib[2][0]) + ib[0][2] * (ib[1][0] * ib[2][1] - ib[1][1] * ib[2][0]);
            if !(ib[0][0] > 0.0 && ib[1][1] > 0.0 && ib[2][2] > 0.0 && det > 0.0) {
                return Err(format!("body `{}`: inertia must be positive definite", b.name));
            }
            let q = quat_normalize(b.orientation.unwrap_or([1.0, 0.0, 0.0, 0.0]));
            let s = &mut y[NS * i..NS * i + NS];
            s[0..3].copy_from_slice(&b.position);
            s[3..7].copy_from_slice(&q);
            s[7..10].copy_from_slice(&b.velocity);
            s[10..13].copy_from_slice(&b.angular_velocity);
            bodies.push(BodyC { name: b.name.clone(), mass: b.mass, ib });
        }
        let find = |n: &str| -> Result<Option<usize>, String> {
            if n == GROUND {
                return Ok(None);
            }
            m.bodies.iter().position(|b| b.name == n).map(Some).ok_or_else(|| format!("unknown body `{n}`"))
        };
        let mut joints = Vec::new();
        let mut nc = 0;
        for j in &m.joints {
            if joints.iter().any(|o: &JointC| o.name == j.name) {
                return Err(format!("joint name `{}` repeated", j.name));
            }
            let a = find(&j.body_a)?;
            let b = find(&j.body_b)?;
            if a == b {
                return Err(format!("joint `{}` joins a body to itself", j.name));
            }
            let k = match (j.kind, j.axis) {
                (JointKind::Spherical, _) => [0.0, 0.0, 1.0],
                (_, Some(ax)) => unit(ax).ok_or_else(|| format!("joint `{}`: zero axis", j.name))?,
                (_, None) => return Err(format!("joint `{}`: {:?} needs an axis", j.name, j.kind)),
            };
            let (u, v) = perp_pair(k);
            let ka = kin_of(&y, a);
            let kb = kin_of(&y, b);
            let local = |kn: &Kin, w: V3| mat_t_vec(&kn.rot, w);
            let rows_n = match j.kind {
                JointKind::Revolute | JointKind::Prismatic => 5,
                JointKind::Spherical => 3,
            };
            joints.push(JointC {
                name: j.name.clone(),
                kind: j.kind,
                a,
                b,
                s_a: local(&ka, sub(j.point, ka.r)),
                s_b: local(&kb, sub(j.point, kb.r)),
                fa: [local(&ka, u), local(&ka, v), local(&ka, k)],
                fb: [local(&kb, u), local(&kb, v), local(&kb, k)],
                rows: (nc, nc + rows_n),
            });
            nc += rows_n;
        }
        let mut motors = Vec::new();
        for mo in &m.motors {
            mo.law.check().map_err(|e| format!("motor `{}`: {e}", mo.name))?;
            let ji = m.joints.iter().position(|j| j.name == mo.joint).ok_or_else(|| format!("motor `{}`: unknown joint `{}`", mo.name, mo.joint))?;
            if joints[ji].kind == JointKind::Spherical {
                return Err(format!("motor `{}`: a spherical joint cannot be driven", mo.name));
            }
            if motors.iter().any(|o: &MotorC| o.joint == ji) {
                return Err(format!("joint `{}` has two motors", mo.joint));
            }
            let f0 = mo.law.eval(0.0).0;
            if f0.abs() > 1e-9 {
                warnings.push(format!("motor `{}`: law(0) = {f0} but the assembly is at 0; Baumgarte pulls it in", mo.name));
            }
            motors.push(MotorC { name: mo.name.clone(), joint: ji, law: mo.law.clone(), row: nc });
            nc += 1;
        }
        let sys = System { bodies, joints, motors, gravity: m.gravity, nc, alpha: opt.alpha, beta: opt.beta };
        let dof = 6 * sys.bodies.len() as i64 - nc as i64;
        if dof < 0 {
            warnings.push(format!("{nc} constraint rows for {} body dofs: redundant joints, reactions are the minimum-norm split", 6 * sys.bodies.len()));
        }
        Ok((sys, y, warnings))
    }

    pub fn nbodies(&self) -> usize {
        self.bodies.len()
    }

    fn angle(&self, y: &[f64], m: &MotorC) -> f64 {
        let j = &self.joints[m.joint];
        let ka = kin_of(y, j.a);
        let kb = kin_of(y, j.b);
        let ua = mat_vec(&ka.rot, j.fa[0]);
        let ub = mat_vec(&kb.rot, j.fb[0]);
        let k = mat_vec(&ka.rot, j.fa[2]);
        dot(cross(ua, ub), k).atan2(dot(ua, ub))
    }

    pub fn motor_refs(&self, y: &[f64]) -> MotorRefs {
        let raw: Vec<f64> = self.motors.iter().map(|m| self.angle(y, m)).collect();
        MotorRefs { total: raw.clone(), raw }
    }

    pub fn update_refs(&self, y: &[f64], refs: &mut MotorRefs) {
        for (i, m) in self.motors.iter().enumerate() {
            let a = self.angle(y, m);
            refs.total[i] += wrap(a - refs.raw[i]);
            refs.raw[i] = a;
        }
    }

    /// Motor coordinate (unwrapped angle, or travel).
    fn motor_coord(&self, y: &[f64], i: usize, refs: &MotorRefs) -> f64 {
        let m = &self.motors[i];
        let j = &self.joints[m.joint];
        match j.kind {
            JointKind::Revolute => refs.total[i] + wrap(self.angle(y, m) - refs.raw[i]),
            _ => {
                let ka = kin_of(y, j.a);
                let kb = kin_of(y, j.b);
                let pa = add(ka.r, mat_vec(&ka.rot, j.s_a));
                let pb = add(kb.r, mat_vec(&kb.rot, j.s_b));
                dot(mat_vec(&ka.rot, j.fa[2]), sub(pb, pa))
            }
        }
    }

    fn rows(&self, y: &[f64], t: f64, refs: &MotorRefs) -> Rows {
        let nb = self.bodies.len();
        let mut r = Rows { phi: vec![0.0; self.nc], jac: Mat::zeros(self.nc, 6 * nb), quad: vec![0.0; self.nc], fd: vec![0.0; self.nc], fdd: vec![0.0; self.nc] };
        for j in &self.joints {
            let ka = kin_of(y, j.a);
            let kb = kin_of(y, j.b);
            let sa = mat_vec(&ka.rot, j.s_a);
            let sb = mat_vec(&kb.rot, j.s_b);
            let d = sub(add(kb.r, sb), add(ka.r, sa));
            let dd = sub(add(kb.v, cross(kb.w, sb)), add(ka.v, cross(ka.w, sa)));
            let fa = j.fa.map(|e| mat_vec(&ka.rot, e));
            let fb = j.fb.map(|e| mat_vec(&kb.rot, e));
            let pq = sub(wxwx(kb.w, sb), wxwx(ka.w, sa));
            let mut row = j.rows.0;
            let point = |r: &mut Rows, row: &mut usize| {
                for i in 0..3 {
                    let mut e = [0.0; 3];
                    e[i] = 1.0;
                    r.phi[*row] = d[i];
                    r.put(*row, j.b, e, cross(sb, e));
                    r.put(*row, j.a, scale(e, -1.0), scale(cross(sa, e), -1.0));
                    r.quad[*row] = pq[i];
                    *row += 1;
                }
            };
            // a fixed in A, b fixed in B: a·b = 0.
            let dot1 = |r: &mut Rows, row: &mut usize, a: V3, b: V3| {
                r.phi[*row] = dot(a, b);
                let ab = cross(a, b);
                r.put(*row, j.a, [0.0; 3], ab);
                r.put(*row, j.b, [0.0; 3], scale(ab, -1.0));
                r.quad[*row] = dot(wxwx(ka.w, a), b) + 2.0 * dot(cross(ka.w, a), cross(kb.w, b)) + dot(a, wxwx(kb.w, b));
                *row += 1;
            };
            // c fixed in A: c·d = 0.
            let dot2 = |r: &mut Rows, row: &mut usize, c: V3| {
                r.phi[*row] = dot(c, d);
                r.put(*row, j.b, c, cross(sb, c));
                r.put(*row, j.a, scale(c, -1.0), add(cross(c, d), cross(c, sa)));
                r.quad[*row] = dot(wxwx(ka.w, c), d) + 2.0 * dot(cross(ka.w, c), dd) + dot(c, pq);
                *row += 1;
            };
            match j.kind {
                JointKind::Spherical => point(&mut r, &mut row),
                JointKind::Revolute => {
                    point(&mut r, &mut row);
                    dot1(&mut r, &mut row, fa[2], fb[0]);
                    dot1(&mut r, &mut row, fa[2], fb[1]);
                }
                JointKind::Prismatic => {
                    dot1(&mut r, &mut row, fa[0], fb[1]);
                    dot1(&mut r, &mut row, fa[0], fb[2]);
                    dot1(&mut r, &mut row, fa[1], fb[2]);
                    dot2(&mut r, &mut row, fa[0]);
                    dot2(&mut r, &mut row, fa[1]);
                }
            }
            debug_assert_eq!(row, j.rows.1);
        }
        for (i, m) in self.motors.iter().enumerate() {
            let j = &self.joints[m.joint];
            let ka = kin_of(y, j.a);
            let kb = kin_of(y, j.b);
            let k = mat_vec(&ka.rot, j.fa[2]);
            let (f, fd, fdd) = m.law.eval(t);
            let row = m.row;
            r.phi[row] = self.motor_coord(y, i, refs) - f;
            r.fd[row] = fd;
            r.fdd[row] = fdd;
            match j.kind {
                JointKind::Revolute => {
                    r.put(row, j.a, [0.0; 3], scale(k, -1.0));
                    r.put(row, j.b, [0.0; 3], k);
                    r.quad[row] = dot(cross(ka.w, k), sub(kb.w, ka.w));
                }
                _ => {
                    let sa = mat_vec(&ka.rot, j.s_a);
                    let sb = mat_vec(&kb.rot, j.s_b);
                    let d = sub(add(kb.r, sb), add(ka.r, sa));
                    let dd = sub(add(kb.v, cross(kb.w, sb)), add(ka.v, cross(ka.w, sa)));
                    let pq = sub(wxwx(kb.w, sb), wxwx(ka.w, sa));
                    r.put(row, j.b, k, cross(sb, k));
                    r.put(row, j.a, scale(k, -1.0), add(cross(k, d), cross(k, sa)));
                    r.quad[row] = dot(wxwx(ka.w, k), d) + 2.0 * dot(cross(ka.w, k), dd) + dot(k, pq);
                }
            }
        }
        r
    }

    fn velocities(y: &[f64], nb: usize) -> Vec<f64> {
        let mut v = vec![0.0; 6 * nb];
        for b in 0..nb {
            v[6 * b..6 * b + 3].copy_from_slice(&y[NS * b + 7..NS * b + 10]);
            v[6 * b + 3..6 * b + 6].copy_from_slice(&y[NS * b + 10..NS * b + 13]);
        }
        v
    }

    /// World inertia and its inverse per body.
    fn inertias(&self, y: &[f64]) -> Vec<(M3, M3)> {
        (0..self.bodies.len())
            .map(|b| {
                let rot = kin_of(y, Some(b)).rot;
                let iw = mat_mul(&mat_mul(&rot, &self.bodies[b].ib), &transpose(&rot));
                (iw, inv3(&iw))
            })
            .collect()
    }

    fn minv_jt(&self, inv: &[(M3, M3)], jac: &Mat) -> Mat {
        // Columns of M⁻¹ Jᵀ (6nb x nc).
        let nb = self.bodies.len();
        let mut out = Mat::zeros(6 * nb, self.nc);
        for c in 0..self.nc {
            for b in 0..nb {
                let im = 1.0 / self.bodies[b].mass;
                for i in 0..3 {
                    out.set(6 * b + i, c, im * jac.get(c, 6 * b + i));
                }
                let ang = [jac.get(c, 6 * b + 3), jac.get(c, 6 * b + 4), jac.get(c, 6 * b + 5)];
                let w = mat_vec(&inv[b].1, ang);
                for i in 0..3 {
                    out.set(6 * b + 3 + i, c, w[i]);
                }
            }
        }
        out
    }

    /// Accelerations, multipliers and constraint violation at `(y, t)`.
    pub fn evaluate(&self, y: &[f64], t: f64, refs: &MotorRefs) -> Result<Eval, String> {
        let nb = self.bodies.len();
        let rows = self.rows(y, t, refs);
        let v = Self::velocities(y, nb);
        let inv = self.inertias(y);
        let mut minv_q = vec![0.0; 6 * nb];
        for b in 0..nb {
            let k = kin_of(y, Some(b));
            for i in 0..3 {
                minv_q[6 * b + i] = self.gravity[i];
            }
            let gyro = scale(cross(k.w, mat_vec(&inv[b].0, k.w)), -1.0);
            let w = mat_vec(&inv[b].1, gyro);
            minv_q[6 * b + 3..6 * b + 6].copy_from_slice(&w);
        }
        let jv = rows.jac.mul_vec(&v);
        let rhs: Vec<f64> = (0..self.nc).map(|i| -rows.quad[i] + rows.fdd[i] - 2.0 * self.alpha * (jv[i] - rows.fd[i]) - self.beta * self.beta * rows.phi[i]).collect();
        let mut lambda = vec![0.0; self.nc];
        let mut acc = minv_q.clone();
        if self.nc > 0 {
            let mjt = self.minv_jt(&inv, &rows.jac);
            let mut a = Mat::zeros(self.nc, self.nc);
            for i in 0..self.nc {
                for k in 0..self.nc {
                    let s: f64 = (0..6 * nb).map(|c| rows.jac.get(i, c) * mjt.get(c, k)).sum();
                    a.set(i, k, s);
                }
            }
            let jmq = rows.jac.mul_vec(&minv_q);
            let b: Vec<f64> = (0..self.nc).map(|i| jmq[i] - rhs[i]).collect();
            let (l, _) = solve_psd(&a, &b)?;
            lambda = l;
            let corr = mjt.mul_vec(&lambda);
            for i in 0..6 * nb {
                acc[i] -= corr[i];
            }
        }
        let mut ydot = vec![0.0; NS * nb];
        for b in 0..nb {
            let s = &y[NS * b..NS * b + NS];
            let q: Quat = [s[3], s[4], s[5], s[6]];
            let w = [s[10], s[11], s[12]];
            let qd = quat_mul([0.0, w[0], w[1], w[2]], q);
            let o = &mut ydot[NS * b..NS * b + NS];
            o[0..3].copy_from_slice(&s[7..10]);
            for i in 0..4 {
                o[3 + i] = 0.5 * qd[i];
            }
            o[7..13].copy_from_slice(&acc[6 * b..6 * b + 6]);
        }
        Ok(Eval { ydot, lambda, phi: rows.phi, jac: rows.jac })
    }

    /// Project the initial velocities onto the joints (and motor speeds): the closest velocity
    /// in the kinetic energy norm.
    pub fn project_velocities(&self, y: &mut [f64], refs: &MotorRefs) -> Result<(), String> {
        if self.nc == 0 {
            return Ok(());
        }
        let nb = self.bodies.len();
        let rows = self.rows(y, 0.0, refs);
        let v = Self::velocities(y, nb);
        let inv = self.inertias(y);
        let mjt = self.minv_jt(&inv, &rows.jac);
        let mut a = Mat::zeros(self.nc, self.nc);
        for i in 0..self.nc {
            for k in 0..self.nc {
                a.set(i, k, (0..6 * nb).map(|c| rows.jac.get(i, c) * mjt.get(c, k)).sum());
            }
        }
        let jv = rows.jac.mul_vec(&v);
        let b: Vec<f64> = (0..self.nc).map(|i| jv[i] - rows.fd[i]).collect();
        let (mu, _) = solve_psd(&a, &b)?;
        let corr = mjt.mul_vec(&mu);
        for bi in 0..nb {
            for i in 0..3 {
                y[NS * bi + 7 + i] -= corr[6 * bi + i];
                y[NS * bi + 10 + i] -= corr[6 * bi + 3 + i];
            }
        }
        Ok(())
    }

    /// One implicit trapezoidal step from `(y, t)`. Returns the Newton iterations used.
    pub fn step(&self, y: &mut Vec<f64>, t: f64, h: f64, refs: &MotorRefs, tol: f64) -> Result<usize, String> {
        let n = y.len();
        let f0 = self.evaluate(y, t, refs)?.ydot;
        let y0 = y.clone();
        let mut x: Vec<f64> = (0..n).map(|i| y0[i] + h * f0[i]).collect();
        let t1 = t + h;
        let resid = |x: &[f64]| -> Result<Vec<f64>, String> {
            let f1 = self.evaluate(x, t1, refs)?.ydot;
            Ok((0..n).map(|i| x[i] - y0[i] - 0.5 * h * (f0[i] + f1[i])).collect())
        };
        let jacobian = |x: &[f64]| -> Result<Mat, String> {
            let g0 = resid(x)?;
            let mut jm = Mat::zeros(n, n);
            let mut xp = x.to_vec();
            for c in 0..n {
                let e = 1e-7 * x[c].abs().max(1.0);
                xp[c] = x[c] + e;
                let g1 = resid(&xp)?;
                xp[c] = x[c];
                for r in 0..n {
                    jm.set(r, c, (g1[r] - g0[r]) / e);
                }
            }
            Ok(jm)
        };
        let mut lu = crate::linalg::Lu::new(&jacobian(&x)?)?;
        let mut refreshed = false;
        for it in 1..=40 {
            let g = resid(&x)?;
            let dx = lu.solve(&g);
            for i in 0..n {
                x[i] -= dx[i];
            }
            if norm(&dx) <= tol * (1.0 + norm(&x)) {
                for b in 0..self.bodies.len() {
                    let q = quat_normalize([x[NS * b + 3], x[NS * b + 4], x[NS * b + 5], x[NS * b + 6]]);
                    x[NS * b + 3..NS * b + 7].copy_from_slice(&q);
                }
                *y = x;
                return Ok(it);
            }
            if it == 15 && !refreshed {
                lu = crate::linalg::Lu::new(&jacobian(&x)?)?;
                refreshed = true;
            }
        }
        Err(format!("trapezoidal step at t = {t:.5} s did not converge (try a smaller dt)"))
    }
}

/// Result of one dynamics evaluation.
pub struct Eval {
    pub ydot: Vec<f64>,
    pub lambda: Vec<f64>,
    pub phi: Vec<f64>,
    pub jac: Mat,
}

fn inv3(m: &M3) -> M3 {
    let mut a = Mat::zeros(3, 3);
    for i in 0..3 {
        for j in 0..3 {
            a.set(i, j, m[i][j]);
        }
    }
    let mut out = [[0.0; 3]; 3];
    for c in 0..3 {
        let mut e = [0.0; 3];
        e[c] = 1.0;
        let x = solve(&a, &e).unwrap_or(vec![0.0; 3]);
        for r in 0..3 {
            out[r][c] = x[r];
        }
    }
    out
}

// MARK: Results

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BodyTrace {
    pub name: String,
    pub position: Vec<V3>,
    pub orientation: Vec<Quat>,
    pub velocity: Vec<V3>,
    pub angular_velocity: Vec<V3>,
    pub acceleration: Vec<V3>,
    pub angular_acceleration: Vec<V3>,
}

/// Force and torque the joint applies to `body_b`, at the joint point (on B), world frame and B
/// frame. Motor effort is not included (see the motor trace).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JointTrace {
    pub name: String,
    pub kind: String,
    pub body_a: String,
    pub body_b: String,
    pub point: Vec<V3>,
    pub force: Vec<V3>,
    pub torque: Vec<V3>,
    pub force_local: Vec<V3>,
    pub torque_local: Vec<V3>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MotorTrace {
    pub name: String,
    pub joint: String,
    /// Angle (rad, unwrapped) or travel (m) from the assembly.
    pub position: Vec<f64>,
    pub velocity: Vec<f64>,
    /// Torque (N m) about the axis or force (N) along it, applied to `body_b`.
    pub effort: Vec<f64>,
    /// effort × velocity, W.
    pub power: Vec<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MotionResult {
    pub t: Vec<f64>,
    pub bodies: Vec<BodyTrace>,
    pub joints: Vec<JointTrace>,
    pub motors: Vec<MotorTrace>,
    pub kinetic: Vec<f64>,
    pub potential: Vec<f64>,
    /// Kinetic + potential, J.
    pub energy: Vec<f64>,
    /// Work done by the motors since t = 0 (trapezoidal integral of power), J.
    pub motor_work: Vec<f64>,
    /// Largest constraint violation (rows of joints only).
    pub constraint_error: Vec<f64>,
    pub steps: usize,
    pub max_newton_iterations: usize,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    A,
    #[default]
    B,
}

impl MotionResult {
    /// The wrench the joint applies to one of its bodies over time, in that body's frame
    /// (ground: world), torque about the joint point; `with_motor` adds the motor effort of
    /// a driven revolute about its axis (the shaft torque). Shaped like `phys/` wrench
    /// histories, ready for [`LoadHistory::from_wrench`].
    pub fn wrench(&self, joint: &str, side: Side, with_motor: bool, mech: &Mechanism) -> Result<WrenchSeries, String> {
        let j = self.joints.iter().find(|j| j.name == joint).ok_or_else(|| format!("unknown joint `{joint}`"))?;
        let body = match side {
            Side::A => j.body_a.clone(),
            Side::B => j.body_b.clone(),
        };
        let trace = self.bodies.iter().find(|b| b.name == body);
        let motor = if with_motor { self.motors.iter().find(|m| m.joint == joint) } else { None };
        let spec = mech.joints.iter().find(|s| s.name == joint);
        let axis0 = spec.and_then(|s| s.axis).and_then(unit);
        let prismatic = spec.is_some_and(|s| s.kind == JointKind::Prismatic);
        let mut out = WrenchSeries { body: body.clone(), source: format!("joint:{joint}"), ..Default::default() };
        // The axis is fixed in body A: world axis at sample i is R_A(i) R_A(0)ᵀ axis0.
        let a_trace = self.bodies.iter().find(|b| b.name == j.body_a);
        for i in 0..self.t.len() {
            let sgn = if side == Side::A { -1.0 } else { 1.0 };
            let mut f = scale(j.force[i], sgn);
            let mut m = scale(j.torque[i], sgn);
            if let (Some(mt), Some(a0)) = (motor, axis0) {
                let axis = match a_trace {
                    Some(at) => {
                        let r0 = quat_to_mat(at.orientation[0]);
                        let ri = quat_to_mat(at.orientation[i]);
                        mat_vec(&ri, mat_t_vec(&r0, a0))
                    }
                    None => a0,
                };
                if prismatic {
                    f = add(f, scale(axis, sgn * mt.effort[i]));
                } else {
                    m = add(m, scale(axis, sgn * mt.effort[i]));
                }
            }
            let (fl, ml, at, acc) = match trace {
                Some(bt) => {
                    let rot = quat_to_mat(bt.orientation[i]);
                    let a = mat_t_vec(&rot, bt.acceleration[i]);
                    let al = mat_t_vec(&rot, bt.angular_acceleration[i]);
                    (mat_t_vec(&rot, f), mat_t_vec(&rot, m), mat_t_vec(&rot, sub(j.point[i], bt.position[i])), [a[0], a[1], a[2], al[0], al[1], al[2]])
                }
                None => (f, m, j.point[i], [0.0; 6]),
            };
            out.t.push(self.t[i]);
            out.force.push(fl);
            out.torque.push(ml);
            out.at.push(at);
            out.accel.push(acc);
        }
        Ok(out)
    }

    /// The same as a fatigue load history (`fx fy fz mx my mz`).
    pub fn loads(&self, joint: &str, side: Side, with_motor: bool, mech: &Mechanism) -> Result<LoadHistory, String> {
        LoadHistory::from_wrench(&self.wrench(joint, side, with_motor, mech)?)
    }
}

/// Run a motion study.
pub fn simulate(mech: &Mechanism, opt: &MotionOptions) -> Result<MotionResult, String> {
    if !(opt.dt > 0.0 && opt.t_end > 0.0 && opt.t_end.is_finite()) {
        return Err("motion: dt and t_end must be > 0".into());
    }
    let nsteps = (opt.t_end / opt.dt).round() as usize;
    if nsteps > 2_000_000 {
        return Err(format!("motion: {nsteps} steps, too many (raise dt)"));
    }
    let every = opt.record_every.max(1);
    let (sys, mut y, warnings) = System::new(mech, opt)?;
    let mut refs = sys.motor_refs(&y);
    sys.project_velocities(&mut y, &refs)?;
    let mut res = MotionResult { warnings, ..Default::default() };
    res.bodies = sys.bodies.iter().map(|b| BodyTrace { name: b.name.clone(), ..Default::default() }).collect();
    res.joints = sys
        .joints
        .iter()
        .zip(&mech.joints)
        .map(|(j, s)| JointTrace { name: j.name.clone(), kind: format!("{:?}", j.kind).to_lowercase(), body_a: s.body_a.clone(), body_b: s.body_b.clone(), ..Default::default() })
        .collect();
    res.motors = sys.motors.iter().map(|m| MotorTrace { name: m.name.clone(), joint: sys.joints[m.joint].name.clone(), ..Default::default() }).collect();
    let mut t = 0.0;
    record(&sys, &y, t, &refs, &mut res)?;
    for k in 1..=nsteps {
        let it = sys.step(&mut y, t, opt.dt, &refs, opt.tol)?;
        res.max_newton_iterations = res.max_newton_iterations.max(it);
        t = k as f64 * opt.dt;
        sys.update_refs(&y, &mut refs);
        if k % every == 0 || k == nsteps {
            record(&sys, &y, t, &refs, &mut res)?;
        }
    }
    res.steps = nsteps;
    Ok(res)
}

fn record(sys: &System, y: &[f64], t: f64, refs: &MotorRefs, res: &mut MotionResult) -> Result<(), String> {
    let ev = sys.evaluate(y, t, refs)?;
    let nb = sys.nbodies();
    let inv = sys.inertias(y);
    let (mut ke, mut pe) = (0.0, 0.0);
    for b in 0..nb {
        let k = kin_of(y, Some(b));
        let s = &y[NS * b..NS * b + NS];
        let tr = &mut res.bodies[b];
        tr.position.push(k.r);
        tr.orientation.push([s[3], s[4], s[5], s[6]]);
        tr.velocity.push(k.v);
        tr.angular_velocity.push(k.w);
        let a = &ev.ydot[NS * b + 7..NS * b + 13];
        tr.acceleration.push([a[0], a[1], a[2]]);
        tr.angular_acceleration.push([a[3], a[4], a[5]]);
        let m = sys.bodies[b].mass;
        ke += 0.5 * m * dot(k.v, k.v) + 0.5 * dot(k.w, mat_vec(&inv[b].0, k.w));
        pe -= m * dot(sys.gravity, k.r);
    }
    for (ji, j) in sys.joints.iter().enumerate() {
        // Generalised force on B (or on A, negated, when B is the ground).
        let (body, sign) = match (j.b, j.a) {
            (Some(b), _) => (Some(b), 1.0),
            (None, a) => (a, -1.0),
        };
        let mut f = [0.0; 3];
        let mut tq = [0.0; 3];
        if let Some(b) = body {
            for r in j.rows.0..j.rows.1 {
                for i in 0..3 {
                    f[i] -= ev.jac.get(r, 6 * b + i) * ev.lambda[r];
                    tq[i] -= ev.jac.get(r, 6 * b + 3 + i) * ev.lambda[r];
                }
            }
        }
        let kb = kin_of(y, body);
        let s_local = if sign > 0.0 { j.s_b } else { j.s_a };
        let p = add(kb.r, mat_vec(&kb.rot, s_local));
        // Torque about the joint point.
        let tp = add(tq, cross(sub(kb.r, p), f));
        let (f, tp) = (scale(f, sign), scale(tp, sign));
        let rb = kin_of(y, j.b).rot;
        let tr = &mut res.joints[ji];
        tr.point.push(p);
        tr.force.push(f);
        tr.torque.push(tp);
        tr.force_local.push(mat_t_vec(&rb, f));
        tr.torque_local.push(mat_t_vec(&rb, tp));
    }
    let v = System::velocities(y, nb);
    let jv = ev.jac.mul_vec(&v);
    let mut power = 0.0;
    for (i, m) in sys.motors.iter().enumerate() {
        let tr = &mut res.motors[i];
        let vel = jv[m.row];
        let eff = -ev.lambda[m.row];
        tr.position.push(sys.motor_coord(y, i, refs));
        tr.velocity.push(vel);
        tr.effort.push(eff);
        tr.power.push(eff * vel);
        power += eff * vel;
    }
    let work = match (res.t.last(), res.motor_work.last()) {
        (Some(&t0), Some(&w0)) => {
            let p0: f64 = res.motors.iter().map(|m| m.power[m.power.len() - 2]).sum();
            w0 + 0.5 * (p0 + power) * (t - t0)
        }
        _ => 0.0,
    };
    let joint_rows = sys.joints.last().map_or(0, |j| j.rows.1);
    res.constraint_error.push(ev.phi[..joint_rows].iter().fold(0.0f64, |m, x| m.max(x.abs())));
    res.t.push(t);
    res.kinetic.push(ke);
    res.potential.push(pe);
    res.energy.push(ke + pe);
    res.motor_work.push(work);
    Ok(())
}
