"""Ball seat in the preshaped hand: where a ball of radius R, pushed into the palm along the
palmar normal, goes deepest before it touches anything (the bottom of the cup formed by the
palm pads, the finger roots and the thumb). Landing the ball there means the first contacts
oppose its motion instead of glancing it off a pad's rounded edge.

Table over ball radius and thumb opposition, in the palm frame (x radial, -y palmar, z
distal), cached in runs/seat_table_<model hash>.npz.
"""
from __future__ import annotations

import math
import os

import mujoco
import numpy as np

from .params import RUNS
from .plant import NU, Cmd, U

RS = np.linspace(0.020, 0.050, 7)
OS = np.array([0.0, 0.5, 1.0])


def _pose_hand(plant, pre, R, o, ap=1.45):
    """Quasi-static preshape (fingers at the aperture `ap` diameters, thumb opposition o)."""
    from .catch import FDP, KP_POS, KP_WRIST, OPP_TONE
    plant.reset()
    s = pre.solve(ap * 2 * R, o)
    x = np.zeros(NU); x[FDP] = s
    kp = np.zeros(NU); kp[FDP] = KP_POS
    for u in ("WFX", "WDV", "PRO"):
        kp[U[u]] = KP_WRIST
    kd = 2 * np.sqrt(kp * plant.act.reflected_mass)
    kd[U["OPP"]] = kd[U["FPL"]] = 20.0
    ff = np.zeros(NU); ff[U["EDC"]] = 8.0; ff[U["EPL"]] = 4.0; ff[U["FPL"]] = 0.5; ff[U["OPP"]] = o * OPP_TONE
    # Park the ball far away while the hand settles.
    plant.d.qpos[plant.ball_q:plant.ball_q + 3] = [1.0, 1.0, 2.0]
    for _ in range(350):
        plant.step(Cmd(x=x, kp=kp, kd=kd, ff=ff))


def _depth_map(plant, R, xs, zs, y_far=-0.20):
    """For each (x, z) in the palm frame, the palm-frame y of the ball centre at first touch
    when it moves along +y (into the palm). Larger = deeper."""
    m, d = plant.m, plant.d
    bg = plant.ball_geom
    m.geom_size[bg][0] = R
    m.geom_rbound[bg] = R
    Rm = d.xmat[plant.palm_body].reshape(3, 3).copy()
    o = d.xpos[plant.palm_body].copy()
    hand = [g for g in plant.hand_geoms if not m.geom(g).name.startswith(("forearm", "elbow"))]
    bb = plant.ball_body
    fromto = np.zeros(6)

    def clear(c):
        d.qpos[plant.ball_q:plant.ball_q + 3] = o + Rm @ c
        mujoco.mj_kinematics(m, d)
        for g in hand:
            if mujoco.mj_geomDistance(m, d, bg, g, 0.002, fromto) < 0.0:
                return False
        return True

    Y = np.full((len(xs), len(zs)), np.nan)
    for i, xx in enumerate(xs):
        for j, zz in enumerate(zs):
            lo, hi = y_far, 0.05  # lo is clear, hi is inside the palm
            if not clear(np.array([xx, lo, zz])):
                continue
            for _ in range(14):
                mid = 0.5 * (lo + hi)
                if clear(np.array([xx, mid, zz])):
                    lo = mid
                else:
                    hi = mid
            Y[i, j] = lo
    return Y


class Seat:
    def __init__(self, plant, pre):
        # Keyed by the model text, as the preshape and envelope tables: a CAD change rebuilds it.
        import hashlib
        key = hashlib.sha1(plant.xml.encode()).hexdigest()[:10]
        path = os.path.join(RUNS, f"seat_table_{key}.npz")
        if os.path.exists(path):
            z = np.load(path)
            self.T = z["T"]
            return
        xs = np.linspace(-0.030, 0.020, 11)
        zs = np.linspace(0.010, 0.065, 12)
        T = np.zeros((len(RS), len(OS), 3))
        for a, R in enumerate(RS):
            for b, o in enumerate(OS):
                _pose_hand(plant, pre, R, o)
                Y = _depth_map(plant, R, xs, zs)
                # Deepest point, smoothed: average the depth over a 3x3 neighbourhood so a
                # narrow notch between two pads does not win over a real cup.
                Yf = np.where(np.isnan(Y), -1.0, Y)
                Ys = Yf.copy()
                for i in range(1, len(xs) - 1):
                    for j in range(1, len(zs) - 1):
                        Ys[i, j] = Yf[i - 1:i + 2, j - 1:j + 2].mean()
                i, j = np.unravel_index(int(np.argmax(Ys)), Ys.shape)
                T[a, b] = [xs[i], Yf[i, j], zs[j]]
        plant.reset()
        self.T = T
        os.makedirs(RUNS, exist_ok=True)
        np.savez(path, T=T, RS=RS, OS=OS)

    def at(self, R, o):
        """Seat centre in the palm frame (x, y, z) for radius R and opposition o."""
        R = float(np.clip(R, RS[0], RS[-1]))
        o = float(np.clip(o, OS[0], OS[-1]))
        out = np.zeros(3)
        for k in range(3):
            # bilinear
            ia = int(np.clip(np.searchsorted(RS, R) - 1, 0, len(RS) - 2)); wa = (R - RS[ia]) / (RS[ia + 1] - RS[ia])
            ib = int(np.clip(np.searchsorted(OS, o) - 1, 0, len(OS) - 2)); wb = (o - OS[ib]) / (OS[ib + 1] - OS[ib])
            t = self.T[:, :, k]
            out[k] = (t[ia, ib] * (1 - wa) * (1 - wb) + t[ia + 1, ib] * wa * (1 - wb)
                      + t[ia, ib + 1] * (1 - wa) * wb + t[ia + 1, ib + 1] * wa * wb)
        return out
