"""Ball sensing and prediction: a 100 Hz camera with latency, noise and dropouts, and an EKF
on position, velocity, a drag factor and a slowly varying extra acceleration (Magnus), so
light spinning balls are predicted from what they do, not from their (unknown) mass."""
from __future__ import annotations

import math
import os

import numpy as np

from .throws import G

CAM_DT = float(os.environ.get("HK5_CAM_DT", "0.010"))  # perception study: frame period


class Camera:
    def __init__(self, throw, rng):
        self.lat = throw.latency
        self.noise = throw.noise
        self.drop = throw.dropout
        self.rng = rng
        self.phase = rng.uniform(0, CAM_DT)
        self.queue = []  # (deliver_at, t_sample, pos)
        self.next_t = self.phase

    def sample(self, t, ball_pos, ball_visible=True):
        """Called every control tick with the true ball position; returns the measurements
        delivered at time t."""
        while self.next_t <= t + 1e-12:
            if ball_visible and self.rng.random() >= self.drop:
                z = ball_pos + self.rng.normal(0, self.noise, 3)
                self.queue.append((self.next_t + self.lat + self.rng.uniform(0, 0.004), self.next_t, z))
            self.next_t += CAM_DT
        out = [q for q in self.queue if q[0] <= t]
        self.queue = [q for q in self.queue if q[0] > t]
        return [(ts, z) for _, ts, z in out]


class BallEKF:
    """State: p(3), v(3), beta (drag accel = -beta |v| v), am(3) extra acceleration."""

    def __init__(self, D_est, noise):
        self.x = None
        self.t = None
        R = D_est / 2
        # Drag factor prior for a 30 g ball of this size (log-uniform mass 2 to 150 g).
        self.beta0 = 0.5 * 1.2 * 0.5 * math.pi * R * R / 0.03
        self.r = noise ** 2 + 1e-6
        self.n = 0
        self.first = []

    def f(self, x, dt):
        p, v, b, am = x[:3], x[3:6], x[6], x[7:10]
        sp = np.linalg.norm(v)
        a = G - b * sp * v + am
        x2 = x.copy()
        x2[:3] = p + v * dt + 0.5 * a * dt * dt
        x2[3:6] = v + a * dt
        return x2

    def F(self, x, dt):
        v, b = x[3:6], x[6]
        sp = max(np.linalg.norm(v), 1e-6)
        dadv = -b * (sp * np.eye(3) + np.outer(v, v) / sp)
        J = np.eye(10)
        J[:3, 3:6] = np.eye(3) * dt + 0.5 * dadv * dt * dt
        J[3:6, 3:6] = np.eye(3) + dadv * dt
        J[:3, 6] = -0.5 * sp * v * dt * dt
        J[3:6, 6] = -sp * v * dt
        J[:3, 7:10] = 0.5 * np.eye(3) * dt * dt
        J[3:6, 7:10] = np.eye(3) * dt
        return J

    def update(self, ts, z):
        if self.x is None:
            self.first.append((ts, z))
            if len(self.first) < 3:
                return
            (t0, z0), (t1, z1), (t2, z2) = self.first[-3:]
            v = (z2 - z0) / (t2 - t0)
            self.x = np.concatenate([z2, v, [self.beta0], np.zeros(3)])
            self.P = np.diag([self.r] * 3 + [4 * self.r / (t2 - t0) ** 2 + 0.5] * 3 + [(2 * self.beta0) ** 2] + [30.0 ** 2] * 3)
            self.t = t2
            self.n = 3
            return
        dt = ts - self.t
        if dt <= 0:
            return
        J = self.F(self.x, dt)
        self.x = self.f(self.x, dt)
        Q = np.zeros((10, 10))
        qa = 0.4 ** 2  # acceleration noise (m/s^2)^2 per s
        Q[:3, :3] = np.eye(3) * qa * dt ** 3 / 3
        Q[3:6, 3:6] = np.eye(3) * qa * dt
        Q[6, 6] = (0.2 * self.beta0) ** 2 * dt
        Q[7:10, 7:10] = np.eye(3) * (3.0 ** 2) * dt
        self.P = J @ self.P @ J.T + Q
        H = np.zeros((3, 10)); H[:, :3] = np.eye(3)
        S = self.P[:3, :3] + np.eye(3) * self.r
        K = self.P[:, :3] @ np.linalg.inv(S)
        self.x = self.x + K @ (z - self.x[:3])
        self.x[6] = max(self.x[6], 0.0)
        self.P = (np.eye(10) - K @ H) @ self.P
        self.t = ts
        self.n += 1

    def predict(self, t_now, horizon=0.7, dt=0.004):
        """Predicted path from the estimate, times relative to t_now. Returns (ts, P, V)."""
        if self.x is None:
            return None
        x = self.x.copy()
        lag = t_now - self.t
        n_lag = max(1, int(lag / 0.002))
        for _ in range(n_lag):
            x = self.f(x, lag / n_lag)
        n = int(horizon / dt)
        ts = np.empty(n); P = np.empty((n, 3)); V = np.empty((n, 3))
        for i in range(n):
            ts[i] = t_now + i * dt
            P[i] = x[:3]; V[i] = x[3:6]
            x = self.f(x, dt)
        return ts, P, V


class BallFit:
    """Batch ballistic fit (perception study, 2026-11-29; the default estimator, HK5_EST=ekf
    for BallEKF): every measurement so
    far fitted at once by Gauss-Newton (MAP) on launch state p0, v0 at the first sample, the
    drag factor (log) and a Magnus term c x v, a = g - kd |v| v + c x v. Weak priors on kd (a
    30 g ball of the seen size, sigma x3.3) and c (0.2 1/s per axis, tuned on 200 training throws). Same interface as BallEKF
    (update, predict, x, n, t)."""

    H = 0.002

    def __init__(self, D_est, noise):
        R = D_est / 2
        self.kd0 = 0.5 * 1.2 * 0.5 * math.pi * R * R / 0.03
        self.sig = math.sqrt(noise ** 2 + 1e-8)
        self.ts, self.zs = [], []
        self.th = None
        self.x = None
        self.t = None
        self.n = 0
        self.dirty = False
        self.s_lkd = float(os.environ.get("HK5_FIT_SKD", "1.2"))
        self.s_c = float(os.environ.get("HK5_FIT_SC", "0.2"))
        self.iters = int(os.environ.get("HK5_FIT_ITERS", "2"))

    @staticmethod
    def acc(P, V, kd, C):
        sp = np.linalg.norm(V, axis=-1, keepdims=True)
        return G - kd[:, None] * sp * V + np.cross(C, V)

    def roll(self, TH, times):
        """Positions (K, len(times), 3) for parameter rows TH (K, 10); times >= t0, sorted."""
        K = TH.shape[0]
        P = TH[:, 0:3].copy(); V = TH[:, 3:6].copy(); kd = np.exp(TH[:, 6]); C = TH[:, 7:10]
        out = np.empty((K, len(times), 3))
        t = self.t0
        j = 0
        h = self.H
        while j < len(times):
            while j < len(times) and times[j] <= t + h:
                u = times[j] - t
                a = self.acc(P, V, kd, C)
                out[:, j] = P + V * u + 0.5 * a * u * u
                j += 1
            if j >= len(times):
                break
            a1 = self.acc(P, V, kd, C)
            Pm = P + V * (0.5 * h); Vm = V + a1 * (0.5 * h)
            a2 = self.acc(Pm, Vm, kd, C)
            P = P + Vm * h
            V = V + a2 * h
            t += h
        return out

    def state_at(self, t):
        TH = self.th[None, :]
        P = TH[:, 0:3].copy(); V = TH[:, 3:6].copy(); kd = np.exp(TH[:, 6]); C = TH[:, 7:10]
        tt = self.t0
        h = self.H
        while tt < t - 1e-12:
            hh = min(h, t - tt)
            a1 = self.acc(P, V, kd, C)
            Pm = P + V * (0.5 * hh); Vm = V + a1 * (0.5 * hh)
            a2 = self.acc(Pm, Vm, kd, C)
            P = P + Vm * hh; V = V + a2 * hh
            tt += hh
        return P[0], V[0], float(kd[0]), C[0]

    def update(self, ts, z):
        self.ts.append(ts); self.zs.append(np.asarray(z, float))
        self.n = len(self.ts)
        self.t = max(self.ts)
        if self.th is None and self.n >= 3:
            o = np.argsort(self.ts)
            t = np.array(self.ts)[o]; Z = np.array(self.zs)[o]
            self.t0 = t[0]
            v = (Z[-1] - Z[0]) / max(t[-1] - t[0], 1e-3)
            v = v - 0.5 * G * (t[-1] - t[0])
            self.th = np.concatenate([Z[0], v, [math.log(self.kd0)], np.zeros(3)])
        self.dirty = self.th is not None
        if self.dirty:
            self.fit()
            P, V, kd, C = self.state_at(self.t)
            self.x = np.concatenate([P, V, [kd], np.cross(C, V)])

    def fit(self):
        if not self.dirty:
            return
        o = np.argsort(self.ts)
        t = np.array(self.ts)[o]; Z = np.array(self.zs)[o]
        lkd0 = math.log(self.kd0)
        eps = np.array([1e-4] * 3 + [1e-3] * 3 + [1e-3] + [1e-3] * 3)
        for _ in range(self.iters):
            TH = np.vstack([self.th[None, :], self.th[None, :] + np.diag(eps)])
            Y = self.roll(TH, t)
            r0 = ((Z - Y[0]) / self.sig).ravel()
            J = -((Y[1:] - Y[0][None]) / eps[:, None, None] / self.sig).reshape(10, -1).T
            # priors
            rp = np.concatenate([[(self.th[6] - lkd0) / self.s_lkd], self.th[7:10] / self.s_c])
            Jp = np.zeros((4, 10)); Jp[0, 6] = 1 / self.s_lkd; Jp[1:, 7:10] = np.eye(3) / self.s_c
            A = np.vstack([J, Jp]); b = np.concatenate([r0, rp])
            if not (np.all(np.isfinite(A)) and np.all(np.isfinite(b))):
                break
            try:
                dx = np.linalg.lstsq(A.T @ A + 1e-6 * np.eye(10), -A.T @ b, rcond=None)[0]
            except np.linalg.LinAlgError:
                break
            if not np.all(np.isfinite(dx)):
                break
            dx[6] = np.clip(dx[6], -1.5, 1.5)
            self.th = self.th + dx
            self.th[6] = np.clip(self.th[6], lkd0 - 5, lkd0 + 5)
        self.dirty = False

    def predict(self, t_now, horizon=0.7, dt=0.004):
        if self.x is None:
            return None
        P, V, kd, C = self.state_at(t_now)
        n = int(horizon / dt)
        ts = np.empty(n); PP = np.empty((n, 3)); VV = np.empty((n, 3))
        kd_a = np.array([kd]); C2 = C[None, :]
        Pc = P[None, :].copy(); Vc = V[None, :].copy()
        for i in range(n):
            ts[i] = t_now + i * dt
            PP[i] = Pc[0]; VV[i] = Vc[0]
            a1 = self.acc(Pc, Vc, kd_a, C2)
            Pm = Pc + Vc * (0.5 * dt); Vm = Vc + a1 * (0.5 * dt)
            a2 = self.acc(Pm, Vm, kd_a, C2)
            Pc = Pc + Vm * dt; Vc = Vc + a2 * dt
        return ts, PP, VV
