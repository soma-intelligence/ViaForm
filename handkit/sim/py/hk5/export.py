"""Showcase episodes for the render workstream (docs/handkit/sim/episodes/r5_*.json).

Each file: every body's world pose (link poses), unit spool excursions, unit drive forces,
motor currents, tendon tensions, ball-hand contacts with normal forces and signed distances,
ball state, and per-frame contact truth (nearest pad's signed gap, its allowed compression,
floating flag), at 500 Hz from first frame to the end of the hold.

    python -m hk5.export <policy_or_cem.json> <eval_name>

Picks named throws from the held-out evaluation (successes over the envelope, one failure).
"""
from __future__ import annotations

import json
import os
import sys

import numpy as np

from .params import DOCS, RUNS, UNITS


def pick(rows):
    """Named showcase throws from the evaluation rows."""
    def first(cond):
        for r in rows:
            if cond(r):
                return r
        return None
    th = lambda r: r["throw"]
    picks = {
        "tennis": first(lambda r: r["success"] and 0.060 <= th(r)["D"] <= 0.072 and 0.04 <= th(r)["mass"] <= 0.07 and th(r)["speed"] >= 5),
        "foam": first(lambda r: r["success"] and th(r)["D"] >= 0.08 and th(r)["mass"] <= 0.01),
        "heavy_fast": first(lambda r: r["success"] and th(r)["mass"] >= 0.11 and th(r)["speed"] >= 6.5),
        "small_spin": first(lambda r: r["success"] and th(r)["D"] <= 0.05 and th(r)["spin_rps"] >= 20),
        "large": first(lambda r: r["success"] and th(r)["D"] >= 0.092),
        "late_sensing": first(lambda r: r["success"] and th(r)["latency"] >= 0.055),
        "failure": first(lambda r: not r["success"] and r["cause"] in ("bounce", "drop", "slip")),
    }
    return {k: v for k, v in picks.items() if v is not None}


def main():
    from .catch import PDEF, PNAMES
    from .episode import World, run
    from .throws import make_throw
    src, ev = sys.argv[1], sys.argv[2]
    j = json.load(open(src))
    pol = None
    params = None
    if j.get("kind") == "policy":
        from .policy import load_policy
        pol = load_policy(src)
    else:
        params = [float(j["params"].get(k, d)) for k, d in zip(PNAMES, PDEF)]
    import glob
    rows = []
    for f in sorted(glob.glob(os.path.join(RUNS, "eval", ev, "c_*.jsonl")))[:20]:
        rows += [json.loads(x) for x in open(f)]
    w = World()
    p = w.plant
    out = os.path.join(DOCS, "episodes")
    os.makedirs(out, exist_ok=True)
    body_names = [p.m.body(i).name for i in range(1, p.m.nbody)]
    index = []
    for label, r in pick(rows).items():
        th = make_throw(r["seed"], w.env)
        o = run(w, th, params=params, policy=pol, record=True)
        frames = o.pop("frames")
        ap = o.pop("ap_log", None)
        doc = {
            "format": "handkit-sim episode r5/1",
            "label": label,
            "units": "m, s, N, A; poses: xpos [x, y, z] and xquat [w, x, y, z] in the world frame (Z up, thrower on +X)",
            "spec_source": "handkit/SPEC.md 4T (R5), actuator handkit/actuator.json, hand model handkit/sim/py/hk5/model.py",
            "body_names": body_names,
            "unit_names": UNITS,
            "ball": {"diameter_m": th.D, "mass_kg": th.mass, "restitution": th.e_ball, "friction": th.mu},
            "throw": {"seed": th.seed, "speed_m_s": th.speed, "spin_rps": th.spin_rps, "latency_s": th.latency, "pose_deg": [float(np.degrees(x)) for x in th.pose]},
            "outcome": {k: o[k] for k in ("success", "cause", "held_s", "first_contact", "fired", "lead_ms", "pen_max_mm", "pen_excess_mm", "floating", "give_mm", "peak_force_n", "ap_at_fire", "ap_max")},
            "frames_note": "every 2 ms; xpos/xquat follow body_names; contacts list ball-hand contacts (dist < 0 = pad compression); contact_truth.signed_gap_mm is the nearest hand geom's signed distance to the ball",
            "frames": frames,
            "aperture_log": ap[::2] if ap else None,
        }
        path = os.path.join(out, f"r5_{label}.json")
        json.dump(doc, open(path, "w"))
        index.append({"file": os.path.basename(path), "label": label, "success": o["success"], "cause": o["cause"], "held_s": round(o["held_s"], 3),
                      "D_mm": round(th.D * 1000, 1), "mass_g": round(th.mass * 1000, 1), "speed": round(th.speed, 2), "frames": len(frames)})
        print(index[-1], flush=True)
    json.dump({"format": "handkit-sim episode index r5/1", "source": os.path.abspath(src), "episodes": index},
              open(os.path.join(out, "r5_index.json"), "w"), indent=1)


if __name__ == "__main__":
    main()
