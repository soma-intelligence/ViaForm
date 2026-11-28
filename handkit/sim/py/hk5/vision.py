"""Ball sensing and prediction: a 100 Hz camera with latency, noise and dropouts, and an EKF
on position, velocity, a drag factor and a slowly varying extra acceleration (Magnus), so
light spinning balls are predicted from what they do, not from their (unknown) mass."""
from __future__ import annotations

import math

import numpy as np

from .throws import G

CAM_DT = 0.010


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
