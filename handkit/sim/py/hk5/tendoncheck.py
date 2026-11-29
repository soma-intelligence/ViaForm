"""Tendon path check against the CAD (tendons.json joint_arms_at_home, else crosses_at_home): the moment arm dL/dq of
every hk5 tendon at the CAD home pose (all joints at their kinematic zero) against the CAD
value, per tendon and joint. Run it on every new CANDIDATE before retraining; a delta over
1.5 mm on a joint the tendon is meant to drive means an hk5 site needs moving.

    python -m hk5.tendoncheck [out.json]   (HK5_CAD_DOCS picks the CAD snapshot)

joint_arms_at_home (CAD 07fb47a1 on) moves each joint alone with every other joint held,
the DIP included, as the MuJoCo tendon Jacobian does; crosses_at_home moves the coupled DIP
with its PIP and divides the EDC slips by the whiffletree divisor. EDC joints are
compared on the slip's own branch (wrist joints on the index slip) (per_branch_dL_dq_mm_per_rad). HK5_ARMS=crosses keeps the
old source.
"""
from __future__ import annotations

import json
import os
import sys

import mujoco
import numpy as np

from .params import DOCS

EDC_BRANCH = {"index": 1, "middle": 2, "ring": 3, "little": 4}


def arms(t):
    """The CAD arm rows of one tendon: joint_arms_at_home when exported and not disabled."""
    if os.environ.get("HK5_ARMS", "joint") != "crosses" and t.get("joint_arms_at_home") is not None:
        return t["joint_arms_at_home"]
    return t.get("crosses_at_home") or []


def cad_arm(t, c):
    f = c["joint"].split("_")[0]
    f = f if f in EDC_BRANCH else "index"  # wrist joints: compared on the index slip
    pb = c.get("per_branch_dL_dq_mm_per_rad")
    if t.get("name") == "edc" and pb and f in EDC_BRANCH and len(pb) > EDC_BRANCH[f]:
        return float(pb[EDC_BRANCH[f]])
    return float(c.get("dL_dq_mm_per_rad", 0.0))


# CAD tendon -> hk5 tendon (spatial or fixed). EDC is one unit with four slips in hk5; the
# CAD lists one path, compared on the index slip for the wrist and on each slip for its finger.
MAP = {
    "fdp_index": ["t_FDP2"], "fdp_middle": ["t_FDP3"], "fdp_ring": ["t_FDP4"], "fdp_little": ["t_FDP5"],
    "edc": ["t_EDC_index", "t_EDC_middle", "t_EDC_ring", "t_EDC_little"],
    "fpl": ["t_FPL"], "epl": ["t_EPL"],
    "opp_opponens": ["t_OPP"], "opp_reposition": ["t_OPP"],
    "tab_abductor": ["t_TAB"], "tab_adductor": ["t_TAB"],
    "wfx_flexor": ["t_WFX"], "wfx_extensor": ["t_WFX"],
    "wdv_radial": ["t_WDV"], "wdv_ulnar": ["t_WDV"],
}
# Closed loops (one spool, two strands): hk5 models them as one fixed tendon whose sign is
# the second strand's, so only |dL/dq| is compared.
LOOPS = {"opp_opponens", "opp_reposition", "tab_abductor", "tab_adductor", "wfx_flexor", "wfx_extensor", "wdv_radial", "wdv_ulnar"}


def dense_J(m, d):
    J = np.zeros((m.ntendon, m.nv))
    for i in range(m.ntendon):
        a, n = m.ten_J_rowadr[i], m.ten_J_rownnz[i]
        J[i, m.ten_J_colind[a:a + n]] = d.ten_J[a:a + n]
    return J


def main():
    from .plant import Plant
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(DOCS, "r5", "tendon_check.json")
    p = Plant()
    m = p.m
    d = mujoco.MjData(m)
    d.qpos[:] = m.qpos0
    mujoco.mj_forward(m, d)
    J = dense_J(m, d)
    tj = p.builder.cad.tendons or {"tendons": []}
    rows = []
    for t in tj["tendons"]:
        names = MAP.get(t.get("name"))
        if not names:
            continue
        for c in arms(t):
            jn = c["joint"]
            try:
                dof = m.jnt_dofadr[m.joint(jn).id]
            except KeyError:
                continue
            ten = names[0]
            if t["name"] == "edc":
                f = jn.split("_")[0]
                ten = f"t_EDC_{f}" if f in ("index", "middle", "ring", "little") else names[0]
            try:
                ti = m.tendon(ten).id
            except KeyError:
                continue
            hk = float(J[ti, dof]) * 1000.0
            cad = cad_arm(t, c)
            loop = t["name"] in LOOPS
            delta = abs(hk) - abs(cad) if loop else hk - cad
            rows.append({"cad_tendon": t["name"], "hk5_tendon": ten, "joint": jn, "cad_mm": round(cad, 2),
                         "hk5_mm": round(hk, 2), "delta_mm": round(delta, 2), "compare": "abs" if loop else "signed"})
    # Closed loops: one spool, two strands; the joint sees half the difference of the two
    # strands' dL/dq (the CAD lists each strand), hk5 has one fixed tendon of coefficient r.
    pairs = [("opp_opponens", "opp_reposition"), ("tab_abductor", "tab_adductor"), ("wfx_flexor", "wfx_extensor"), ("wdv_radial", "wdv_ulnar")]
    byname = {t.get("name"): {c["joint"]: cad_arm(t, c) for c in arms(t)} for t in tj["tendons"]}
    loops = []
    for a_, b_ in pairs:
        if a_ not in byname or b_ not in byname:
            continue
        ten = MAP[a_][0]
        ti = m.tendon(ten).id
        for jn in sorted(set(byname[a_]) | set(byname[b_])):
            try:
                dof = m.jnt_dofadr[m.joint(jn).id]
            except KeyError:
                continue
            net = (byname[a_].get(jn, 0.0) - byname[b_].get(jn, 0.0)) / 2.0
            hk = float(J[ti, dof]) * 1000.0
            loops.append({"cad_loop": f"{a_} / {b_}", "hk5_tendon": ten, "joint": jn, "cad_net_mm": round(net, 2),
                          "hk5_mm": round(hk, 2), "delta_mm": round(abs(hk) - abs(net), 2)})
    rows = [r for r in rows if r["compare"] == "signed"]
    big = [r for r in rows + loops if abs(r["delta_mm"]) > 1.5]
    res = {"cad": p.builder.cad.summary() if hasattr(p.builder.cad, "summary") else None,
           "note": "hk5 dL/dq at the CAD home pose against tendons.json " + ("crosses_at_home" if os.environ.get("HK5_ARMS") == "crosses" else "joint_arms_at_home (each joint alone; EDC finger joints per slip)") + " (mm per rad); loops compared in magnitude",
           "n": len(rows) + len(loops), "over_1p5_mm": len(big), "rows": rows, "loops": loops}
    os.makedirs(os.path.dirname(out), exist_ok=True)
    json.dump(res, open(out, "w"), indent=1)
    for r in big:
        print(r)
    print(f"{len(rows) + len(loops)} tendon-joint pairs, {len(big)} off by more than 1.5 mm -> {out}")


if __name__ == "__main__":
    main()
