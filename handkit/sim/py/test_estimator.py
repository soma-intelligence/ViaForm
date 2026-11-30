"""Estimator default (2026-11-29): BallFit with the rolling freeze unless HK5_EST=ekf.

    cd handkit/sim/py && ../.venv/bin/python -m unittest test_estimator
"""
from __future__ import annotations

import os
import subprocess
import sys
import unittest

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))


def _flags(**env):
    e = {k: v for k, v in os.environ.items() if not k.startswith("HK5_EST") and k != "HK5_ROLL"}
    e.update(env)
    e["PYTHONPATH"] = HERE
    code = "from hk5 import catch; print(catch.EST, catch.ROLL)"
    r = subprocess.run([sys.executable, "-c", code], env=e, cwd=HERE, capture_output=True, text=True)
    return r.returncode, r.stdout.strip(), r.stderr


class EstimatorDefault(unittest.TestCase):
    def test_default_is_fit_with_roll(self):
        self.assertEqual(_flags()[:2], (0, "fit 1"))

    def test_ekf_keeps_the_old_freeze(self):
        self.assertEqual(_flags(HK5_EST="ekf")[:2], (0, "ekf 0"))

    def test_roll_override(self):
        self.assertEqual(_flags(HK5_EST="ekf", HK5_ROLL="1")[:2], (0, "ekf 1"))
        self.assertEqual(_flags(HK5_ROLL="0")[:2], (0, "fit 0"))

    def test_unknown_estimator_refused(self):
        self.assertNotEqual(_flags(HK5_EST="kalman")[0], 0)


class BallFitPredicts(unittest.TestCase):
    def test_drag_path_end_point(self):
        """Noisy 100 Hz samples of a dragged 30 g ball over its first 0.3 s: BallFit's end
        point 0.1 s later is within 10 mm of the truth (study bench at 100 ms: median 12 mm)."""
        sys.path.insert(0, HERE)
        from hk5.throws import G
        from hk5.vision import BallFit
        D = 0.067
        kd = 0.5 * 1.2 * 0.5 * np.pi * (D / 2) ** 2 / 0.03
        p = np.array([0.0, -2.0, 1.2]); v = np.array([0.3, 6.0, 2.5])
        h = 0.0005
        truth = []
        for i in range(int(0.4 / h) + 1):
            truth.append((i * h, p.copy()))
            a = G - kd * np.linalg.norm(v) * v
            p = p + v * h + 0.5 * a * h * h
            v = v + a * h
        rng = np.random.default_rng(7)
        est = BallFit(D, 0.002)
        for t, x in truth:
            if t <= 0.3 + 1e-9 and abs(t / 0.01 - round(t / 0.01)) < 1e-6:
                est.update(t, x + rng.normal(0, 0.002, 3))
        ts, P, _ = est.predict(0.3, horizon=0.11, dt=0.002)
        j = int(np.argmin(abs(ts - 0.4)))
        err = np.linalg.norm(P[j] - truth[-1][1])
        self.assertLess(err, 0.010, f"end-point error {err * 1000:.1f} mm")


if __name__ == "__main__":
    unittest.main()
