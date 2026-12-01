"""Cross-check of the ball-pad contact between MuJoCo (training engine) and viaform-phys
(ViaForm's own engine): the same pad law and restitution on a fixed 6 mm pad, over ball mass,
radius, impact speed and target restitution (81 cases). The phys side is the Rust binary
handkit/sim/src/bin/r5_crosscheck.rs; the MuJoCo side builds the contact exactly as
contact.py does for a hand pad (direct solref from the pad law, solimp rising over the
allowed compression), with the pad fixed (reduced mass = ball mass).

    python -m hk5.crosscheck   (writes docs/handkit/sim/r5/crosscheck.json)
"""
from __future__ import annotations

import json
import math
import os
import subprocess

import mujoco
import numpy as np

from .contact import zeta_for
from .params import DOCS, ROOT

PAD_E = 4.0e6
STRAIN = 0.5
PAD_T = 0.006


def mj_case(m, r, v, e):
    dt = 0.0000625 if m < 0.006 else (0.000125 if m < 0.02 else 0.00025)
    K = math.pi * PAD_E * r * STRAIN
    k = min(K / m, (0.5 / dt) ** 2)
    b = 2 * zeta_for(e) * math.sqrt(k)
    allow = PAD_T * STRAIN
    xml = f"""<mujoco><option timestep="{dt}" gravity="0 0 0" integrator="implicitfast"/>
<worldbody>
<geom name="pad" type="box" size="0.1 0.1 0.003" pos="0 0 -0.003" priority="1" solref="{-k} {-b}" solimp="0.9 0.9999 {allow} 0.5 2" friction="0.8 0.005 0.0002" condim="3"/>
<body name="ball" pos="0 0 {r + 0.002}"><freejoint/><geom type="sphere" size="{r}" mass="{m}" condim="3" friction="0.8 0.005 0.0002"/></body>
</worldbody></mujoco>"""
    model = mujoco.MjModel.from_xml_string(xml)
    d = mujoco.MjData(model)
    d.qvel[2] = -v
    pen = 0.0
    vout = 0.0
    t_in = t_out = None
    for i in range(int(0.05 / dt)):
        mujoco.mj_step(model, d)
        dz = d.qpos[2] - r
        if dz < 0:
            pen = max(pen, -dz)
            if t_in is None:
                t_in = i * dt
        elif t_in is not None and t_out is None:
            t_out = i * dt
        vout = max(vout, d.qvel[2])
    return {"rebound": vout / v, "pen_mm": pen * 1000, "contact_ms": None if t_out is None else (t_out - t_in) * 1000, "k_mj": k, "capped": k < K / m}


def main():
    exe = os.path.join(ROOT, "target", "release", "r5_crosscheck")
    phys = json.loads(subprocess.run([exe], capture_output=True, text=True, check=True).stdout)
    rows = []
    for ph in phys:
        mj = mj_case(ph["mass"], ph["radius"], ph["speed"], ph["e_target"])
        rows.append({"mass_kg": ph["mass"], "radius_m": ph["radius"], "speed_m_s": ph["speed"], "e_target": ph["e_target"],
                     "rebound_phys": ph["rebound"], "rebound_mujoco": mj["rebound"],
                     "pen_mm_phys": ph["pen_mm"], "pen_mm_mujoco": mj["pen_mm"], "allow_mm": ph["allow_mm"],
                     "contact_ms_phys": ph["contact_ms"], "contact_ms_mujoco": mj["contact_ms"], "mujoco_stiffness_capped": mj["capped"]})
    a = np.array([[r["rebound_phys"], r["rebound_mujoco"], r["pen_mm_phys"], r["pen_mm_mujoco"], r["e_target"]] for r in rows], float)
    ok = np.isfinite(a).all(axis=1)
    a = a[ok]
    dre = np.abs(a[:, 0] - a[:, 1])
    pr = a[:, 3] / np.maximum(a[:, 2], 1e-9)
    summ = {
        "cases": len(rows), "finite": int(ok.sum()),
        "rebound_abs_diff_mean": float(dre.mean()), "rebound_abs_diff_p95": float(np.percentile(dre, 95)),
        "rebound_err_vs_target_phys_mean": float(np.mean(np.abs(a[:, 0] - a[:, 4]))),
        "rebound_err_vs_target_mujoco_mean": float(np.mean(np.abs(a[:, 1] - a[:, 4]))),
        "penetration_ratio_mujoco_over_phys_median": float(np.median(pr)),
        "penetration_ratio_p5_p95": [float(np.percentile(pr, 5)), float(np.percentile(pr, 95))],
        "within_0p05_rebound_pct": float(100 * np.mean(dre <= 0.05)),
        "within_20pct_penetration_pct": float(100 * np.mean(np.abs(pr - 1) <= 0.2)),
        "cases_over_allowance_phys": int(sum(1 for r in rows if r["pen_mm_phys"] > r["allow_mm"])),
        "cases_over_allowance_mujoco": int(sum(1 for r in rows if r["pen_mm_mujoco"] > r["allow_mm"])),
    }
    out = os.path.join(DOCS, "r5")
    os.makedirs(out, exist_ok=True)
    json.dump({"what": "ball on a fixed 6 mm TPU pad, pad law and restitution of hk5/contact.py, MuJoCo 4.0.1 vs viaform-phys (SAP contact)",
               "summary": summ, "rows": rows}, open(os.path.join(out, "crosscheck.json"), "w"), indent=1)
    print(json.dumps(summ, indent=1))


if __name__ == "__main__":
    main()
