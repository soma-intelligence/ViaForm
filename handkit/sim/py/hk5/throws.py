"""R5 throw randomisation (SPEC 4T) and the reach envelope.

Seeds: training uses seeds < 10^8, held-out evaluation uses seeds >= 10^9 (never drawn in
training); the fw-in-the-loop run uses its own block 2 x 10^9.

A throw is built backwards from its arrival: a wrist + pronation pose is drawn in the envelope
(the catch is reachable by construction), the incoming direction inside the 60 deg cone
around the thrower axis (-X world) and within 35 deg of that pose's palm normal, the ball
centre arrives touching the cup pad plus an aim error (disc of 15 mm radius across the path),
and the flight is integrated back with gravity, quadratic drag and Magnus lift for the
pre-flight time (0.35 to 0.55 s; the direction is redrawn when the launch point would be
under 0.2 m; the flight is shortened when the launch speed would pass 30 m/s).
"""
from __future__ import annotations

import math
import os
from dataclasses import dataclass, asdict

import mujoco
import numpy as np

from .params import DEG, RUNS

RHO = 1.2
G = np.array([0.0, 0.0, -9.81])
CD = 0.5  # sphere, subcritical (about 0.47 smooth to 0.55 rough), Achenbach 1972
A0 = np.array([-1.0, 0.0, 0.0])  # thrower axis: balls travel toward -X
CONE_HALF = 30 * DEG

TRAIN_BASE = 0
HELDOUT_BASE = 1_000_000_000
FW_BASE = 2_000_000_000


def lift_coeff(S):
    """Magnus lift coefficient vs spin parameter S = r w / v (Sawicki, Hubbard and Stronge
    2003, baseball fit), capped at 0.35."""
    cl = 1.5 * S if S < 0.1 else 0.09 + 0.6 * S
    return min(cl, 0.35)


def aero_accel(v, w, R, m):
    sp = np.linalg.norm(v)
    if sp < 1e-6:
        return G.copy()
    A = math.pi * R * R
    a = G - 0.5 * RHO * CD * A * sp * v / m
    wn = np.linalg.norm(w)
    if wn > 1e-6:
        S = R * wn / sp
        cl = lift_coeff(S)
        dirn = np.cross(w / wn, v / sp)
        nd = np.linalg.norm(dirn)
        if nd > 1e-9:
            a = a + 0.5 * RHO * cl * A * sp * sp * dirn / nd / m
    return a


def _acc(vx, vy, vz, wx, wy, wz, wn, kd, km, R):
    """Scalar version of aero_accel (fast path for the throw integration)."""
    sp = math.sqrt(vx * vx + vy * vy + vz * vz)
    if sp < 1e-9 or not math.isfinite(sp):
        return 0.0, 0.0, -9.81
    ax = -kd * sp * vx
    ay = -kd * sp * vy
    az = -9.81 - kd * sp * vz
    if wn > 1e-6:
        S = R * wn / sp
        cl = 1.5 * S if S < 0.1 else 0.09 + 0.6 * S
        cl = min(cl, 0.35)
        cx = wy * vz - wz * vy
        cy = wz * vx - wx * vz
        cz = wx * vy - wy * vx
        cn = math.sqrt(cx * cx + cy * cy + cz * cz)
        if cn > 1e-12:
            f = km * cl * sp * sp / cn
            ax += f * cx; ay += f * cy; az += f * cz
    return ax, ay, az


def integrate(p, v, w, R, m, T, dt=0.0005):
    """RK4 of the flight for time T (negative T integrates backwards)."""
    n = max(1, int(abs(T) / dt))
    h = T / n
    A = math.pi * R * R
    kd = 0.5 * RHO * CD * A / m
    km = 0.5 * RHO * A / m
    wx, wy, wz = float(w[0]), float(w[1]), float(w[2])
    wn = math.sqrt(wx * wx + wy * wy + wz * wz)
    px, py, pz = float(p[0]), float(p[1]), float(p[2])
    vx, vy, vz = float(v[0]), float(v[1]), float(v[2])
    for _ in range(n):
        a1 = _acc(vx, vy, vz, wx, wy, wz, wn, kd, km, R)
        v2 = (vx + 0.5 * h * a1[0], vy + 0.5 * h * a1[1], vz + 0.5 * h * a1[2])
        a2 = _acc(*v2, wx, wy, wz, wn, kd, km, R)
        v3 = (vx + 0.5 * h * a2[0], vy + 0.5 * h * a2[1], vz + 0.5 * h * a2[2])
        a3 = _acc(*v3, wx, wy, wz, wn, kd, km, R)
        v4 = (vx + h * a3[0], vy + h * a3[1], vz + h * a3[2])
        a4 = _acc(*v4, wx, wy, wz, wn, kd, km, R)
        px += h / 6 * (vx + 2 * v2[0] + 2 * v3[0] + v4[0])
        py += h / 6 * (vy + 2 * v2[1] + 2 * v3[1] + v4[1])
        pz += h / 6 * (vz + 2 * v2[2] + 2 * v3[2] + v4[2])
        vx += h / 6 * (a1[0] + 2 * a2[0] + 2 * a3[0] + a4[0])
        vy += h / 6 * (a1[1] + 2 * a2[1] + 2 * a3[1] + a4[1])
        vz += h / 6 * (a1[2] + 2 * a2[2] + 2 * a3[2] + a4[2])
        if abs(vx) + abs(vy) + abs(vz) > 1e4:
            return np.array([px, py, pz]), np.array([np.inf, np.inf, np.inf])
    return np.array([px, py, pz]), np.array([vx, vy, vz])


@dataclass
class Throw:
    seed: int
    D: float           # m
    mass: float        # kg
    e_ball: float      # restitution on a hard surface
    mu: float
    speed: float       # at arrival, m/s
    spin_rps: float
    spin_axis: tuple
    inertia_k: float   # 0.4 solid, 0.667 thin shell
    pose: tuple        # (pro, flex, dev) rad used to build the throw (not given to the robot)
    arrive: tuple      # ball centre at arrival
    v_arrive: tuple
    t_pre: float
    p0: tuple
    v0: tuple
    w: tuple           # spin vector rad/s
    cone_deg: float    # angle of the incoming direction from the thrower axis
    aim_mm: float
    # robot side randomisation
    latency: float
    noise: float       # m, 1 sigma per axis
    dropout: float
    strength: tuple    # per unit x0.8..1.2
    k_tendon: float    # x0.8..1.2
    d_est_err: float   # relative error of the seen diameter


class Envelope:
    """FK table of the cup (pad centre) and palm normal over pronation, wrist flexion and
    deviation, fingers at rest."""

    def __init__(self, plant, step_deg=4.0):
        import hashlib
        key = hashlib.sha1(plant.xml.encode()).hexdigest()[:10]
        path = os.path.join(RUNS, f"envelope_{step_deg:.0f}_{key}.npz")
        h = plant.hand
        self.pro = np.arange(h.pro_range_deg[0], h.pro_range_deg[1] + 1e-9, step_deg) * DEG
        self.flex = np.arange(h.wrist_flex_deg[0], h.wrist_flex_deg[1] + 1e-9, step_deg) * DEG
        self.dev = np.arange(h.wrist_dev_deg[0], h.wrist_dev_deg[1] + 1e-9, step_deg) * DEG
        if os.path.exists(path):
            z = np.load(path)
            if z["cup"].shape[0] == len(self.pro) * len(self.flex) * len(self.dev) and "zax" in z:
                self.poses, self.cup, self.n, self.zax = z["poses"], z["cup"], z["n"], z["zax"]
                return
        m = plant.m
        d = mujoco.MjData(m)
        poses, cups, ns, zs = [], [], [], []
        for a in self.pro:
            for b in self.flex:
                for c in self.dev:
                    d.qpos[:] = m.qpos0
                    d.qpos[plant.qadr["pro"]] = a
                    d.qpos[plant.qadr["wrist_flex"]] = b
                    d.qpos[plant.qadr["wrist_dev"]] = c
                    mujoco.mj_kinematics(m, d)
                    poses.append((a, b, c))
                    cups.append(d.site_xpos[plant.cup_site].copy())
                    R = d.xmat[plant.palm_body].reshape(3, 3)
                    ns.append(-R[:, 1])  # palmar normal = -Y of the palm
                    zs.append(R[:, 2].copy())  # distal axis of the palm (copy: R is a view of d.xmat)
        self.poses, self.cup, self.n, self.zax = np.array(poses), np.array(cups), np.array(ns), np.array(zs)
        os.makedirs(RUNS, exist_ok=True)
        np.savez(path, poses=self.poses, cup=self.cup, n=self.n, zax=self.zax)

    def catch_point(self, i, R, depth=0.0, height=None):
        """Ball centre when it touches the palm pad, raised distally so the ball clears the
        thumb base (the thumb leaves the palm 12 mm above the wrist, palmar)."""
        h = catch_height(R) if height is None else height
        xax = np.cross(-self.n[i], self.zax[i])
        return self.cup[i] + self.n[i] * (R + depth) + self.zax[i] * h + xax * catch_ulnar(R)

    def sample(self, rng, inner=0.85):
        """A pose drawn uniformly inside the inner part of each range."""
        while True:
            i = rng.integers(len(self.poses))
            p = self.poses[i]
            h = [(self.pro[0], self.pro[-1]), (self.flex[0], self.flex[-1]), (self.dev[0], self.dev[-1])]
            ok = all(lo + (1 - inner) / 2 * (hi - lo) <= x <= hi - (1 - inner) / 2 * (hi - lo) for x, (lo, hi) in zip(p, h))
            if ok:
                return i


def catch_ulnar(R):
    """Palm-frame x offset of the catch point from the cup site (m, negative = ulnar): the
    ball lands ulnar of the thumb metacarpal (which stands out of the palm when opposed),
    more so for large balls. The palm has no real seat (seat.py depth maps: the pads give no
    cup), so this is a placement rule, see cad_requests.md."""
    return float(-0.009 - 0.6 * max(0.0, R - 0.030))


def catch_height(R):
    """Palm-frame z offset of the catch point from the cup site (m): palm centre, between the
    heel pads and the distal palm pad, below the finger roots so the flexing fingers wrap the
    ball instead of hooding over it."""
    return 0.008


def unit_in_cone(rng, axis, half):
    """Uniform direction inside a cone of half angle `half` around `axis`."""
    ct = rng.uniform(math.cos(half), 1.0)
    st = math.sqrt(1 - ct * ct)
    ph = rng.uniform(0, 2 * math.pi)
    a = axis / np.linalg.norm(axis)
    t1 = np.cross(a, [0, 0, 1.0])
    if np.linalg.norm(t1) < 1e-6:
        t1 = np.cross(a, [0, 1.0, 0])
    t1 /= np.linalg.norm(t1)
    t2 = np.cross(a, t1)
    return ct * a + st * (math.cos(ph) * t1 + math.sin(ph) * t2)


# Curriculum stages (training only; the pass criterion is always on the full SPEC ranges).
STAGES = {
    "easy": {"speed": (2.0, 4.0), "e": (0.3, 0.5), "spin": 5.0, "lat": (0.020, 0.030), "noise": (0.001, 0.0015), "drop": 0.0, "mu": (0.6, 1.2)},
    "mid": {"speed": (2.0, 6.5), "e": (0.3, 0.7), "spin": 15.0, "lat": (0.020, 0.045), "noise": (0.001, 0.003), "drop": 0.05},
    "full": {},
}


def make_throw(seed: int, env: Envelope, nunits=11, ranges=None) -> Throw:
    rng = np.random.default_rng(seed)
    r = ranges or {}
    D = rng.uniform(*r.get("D", (0.040, 0.100)))
    mass = math.exp(rng.uniform(math.log(r.get("mass", (0.002, 0.150))[0]), math.log(r.get("mass", (0.002, 0.150))[1])))
    e_ball = rng.uniform(*r.get("e", (0.3, 0.9)))
    mu = rng.uniform(*r.get("mu", (0.3, 1.2)))
    speed = rng.uniform(*r.get("speed", (2.0, 9.0)))
    spin = rng.uniform(0, r.get("spin", 30.0))
    ax = rng.normal(size=3); ax /= np.linalg.norm(ax)
    inertia_k = 0.4 if rng.random() < 0.5 else 2.0 / 3.0
    R = D / 2
    t_pre0 = rng.uniform(0.35, 0.55)
    for _ in range(10000):
        i = env.sample(rng)
        n = env.n[i]
        u = unit_in_cone(rng, A0, CONE_HALF)
        if np.dot(-u, n) < math.cos(35 * DEG):
            continue
        # Launch point at or above 0.2 m (a throw from knee height or higher), else redraw.
        pa = env.catch_point(i, R)
        p0, v0 = integrate(pa.copy(), speed * u, spin * 2 * math.pi * ax, R, mass, -t_pre0, dt=0.002)
        if not np.all(np.isfinite(v0)) or np.linalg.norm(v0) > 30.0 or p0[2] >= 0.2:
            break
    arrive = env.catch_point(i, R)
    # Aim error: uniform in a 15 mm disc across the path.
    t1 = np.cross(u, [0, 0, 1.0]); t1 /= np.linalg.norm(t1); t2 = np.cross(u, t1)
    rr = 0.015 * math.sqrt(rng.random()); ph = rng.uniform(0, 2 * math.pi)
    off = rr * (math.cos(ph) * t1 + math.sin(ph) * t2)
    arrive = arrive + off
    v_a = speed * u
    w = spin * 2 * math.pi * ax
    t_pre = t_pre0
    while True:
        p0, v0 = integrate(arrive.copy(), v_a.copy(), w, R, mass, -t_pre)
        # Light, large balls lose speed fast: shorten the flight (down to 0.22 s, the sensing
        # needs about 0.15 s) so the launch stays <= 30 m/s; past that the arrival speed itself
        # is lowered (a 2 g, 100 mm ball cannot reach the hand at 9 m/s from a human throw).
        # `speed` then records the real arrival speed.
        ok = np.all(np.isfinite(v0)) and np.all(np.isfinite(p0))
        if ok and np.linalg.norm(v0) <= 30.0 and p0[2] >= 0.05:
            break
        if t_pre > 0.22:
            t_pre = max(0.22, t_pre * 0.9)
        else:
            speed *= 0.93
            v_a = speed * u
    th = Throw(
        seed=seed, D=D, mass=mass, e_ball=e_ball, mu=mu, speed=speed, spin_rps=spin, spin_axis=tuple(ax), inertia_k=inertia_k,
        pose=tuple(env.poses[i]), arrive=tuple(arrive), v_arrive=tuple(v_a), t_pre=t_pre, p0=tuple(p0), v0=tuple(v0), w=tuple(w),
        cone_deg=math.degrees(math.acos(max(-1, min(1, float(np.dot(u, A0)))))), aim_mm=rr * 1000,
        latency=rng.uniform(*r.get("lat", (0.020, 0.060))), noise=rng.uniform(*r.get("noise", (0.001, 0.004))), dropout=rng.uniform(0.0, r.get("drop", 0.10)),
        strength=tuple(rng.uniform(0.8, 1.2, nunits)), k_tendon=rng.uniform(0.8, 1.2), d_est_err=rng.normal(0, 0.03),
    )
    # Sensing what-ifs (perception study, 2026-11-29), after every draw so the throw itself
    # and the rest of the randomisation are unchanged: HK5_SENSE_NOISE (m), HK5_SENSE_LAT (s),
    # HK5_SENSE_DROP (fraction), HK5_SENSE_NOISE_X scales the drawn noise.
    if os.environ.get("HK5_SENSE_NOISE"):
        th.noise = float(os.environ["HK5_SENSE_NOISE"])
    if os.environ.get("HK5_SENSE_NOISE_X"):
        th.noise *= float(os.environ["HK5_SENSE_NOISE_X"])
    if os.environ.get("HK5_SENSE_LAT"):
        th.latency = float(os.environ["HK5_SENSE_LAT"])
    if os.environ.get("HK5_SENSE_DROP"):
        th.dropout = float(os.environ["HK5_SENSE_DROP"])
    return th
