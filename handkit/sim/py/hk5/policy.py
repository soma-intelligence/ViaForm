"""Catch policy: gain scheduling over what the robot sees at decision time (ball diameter from
vision, approach speed from the EKF, mass from the EKF drag estimate). Each cell of the table
holds the 17 controller parameters found by the cross-entropy search on throws drawn inside
that cell (bincem.py); cells are blended by trilinear weights on the cell centres so the
parameters change smoothly across the envelope.

The observation vector is catch.Controller.observation (12 values): [0] D_est / 0.1 m,
[1] speed / 9 m/s, [7] drag acceleration / 50 m/s^2. Mass estimate: drag beta = a_drag / v^2,
m = rho Cd A / (2 beta) with Cd 0.5 (the EKF prior's model).
"""
from __future__ import annotations

import json
import math

import numpy as np

from .catch import PDEF, PNAMES

# Cell edges (SPEC 4T ranges): diameter m, speed m/s, mass kg.
D_EDGES = [0.040, 0.060, 0.080, 0.100]
V_EDGES = [2.0, 4.5, 6.5, 9.0]
M_EDGES = [0.002, 0.020, 0.150]


def cells():
    out = []
    for a in range(len(D_EDGES) - 1):
        for b in range(len(V_EDGES) - 1):
            for c in range(len(M_EDGES) - 1):
                out.append(((D_EDGES[a], D_EDGES[a + 1]), (V_EDGES[b], V_EDGES[b + 1]), (M_EDGES[c], M_EDGES[c + 1])))
    return out


def features(obs):
    D = float(obs[0]) * 0.1
    sp = max(float(obs[1]) * 9.0, 0.5)
    a_drag = max(float(obs[7]) * 50.0, 1e-6)
    beta = a_drag / (sp * sp)
    R = D / 2
    m = 0.5 * 1.2 * 0.5 * math.pi * R * R / beta
    return D, sp, m


def _w1(x, edges, log=False):
    """Weights over cells along one axis (linear between cell centres)."""
    f = (lambda v: math.log(v)) if log else (lambda v: v)
    cen = [0.5 * (f(edges[i]) + f(edges[i + 1])) for i in range(len(edges) - 1)]
    x = f(min(max(x, edges[0]), edges[-1]))
    w = np.zeros(len(cen))
    if x <= cen[0]:
        w[0] = 1
    elif x >= cen[-1]:
        w[-1] = 1
    else:
        for i in range(len(cen) - 1):
            if cen[i] <= x <= cen[i + 1]:
                t = (x - cen[i]) / (cen[i + 1] - cen[i])
                w[i], w[i + 1] = 1 - t, t
    return w


class TablePolicy:
    def __init__(self, table, default=None):
        self.table = np.asarray(table, float)  # (n_cells, NPAR)
        self.default = np.asarray(default if default is not None else PDEF, float)

    def __call__(self, obs):
        D, sp, m = features(obs)
        wd, wv, wm = _w1(D, D_EDGES), _w1(sp, V_EDGES), _w1(m, M_EDGES, log=True)
        w = np.einsum("a,b,c->abc", wd, wv, wm).ravel()
        return w @ self.table


def load_policy(path):
    j = json.load(open(path))
    assert j.get("kind") == "policy"
    table = [[float(c["params"].get(k, d)) for k, d in zip(PNAMES, PDEF)] for c in j["cells"]]
    return TablePolicy(table)
