"""Training-seed diagnostics: N throws (seeds from 6e7, inside the training block < 1e8) with
one parameter set; failure modes and contact timing. Never used on held-out seeds.

    python -m hk5.diag <name> <params.json|policy.json> [n] [seed0]   -> runs/train_diag/<name>.json
"""
from __future__ import annotations

import json
import os
import sys
import time

import numpy as np

from .params import RUNS


def job(world, payload):
    from .episode import run
    from .pool import throw_summary
    from .throws import make_throw
    seed, params, pol_path = payload
    pol = None
    if pol_path:
        from .policy import load_policy
        pol = load_policy(pol_path)
    from .throws import STAGES
    rg = dict(STAGES[os.environ.get("HK5_STAGE", "full")])
    # Sensing what-if (elbow study, 2026-11-28): HK5_SENSE_NOISE (m), HK5_SENSE_LAT (s) and
    # HK5_SENSE_DROP fix the camera noise, latency and dropout (the throw itself is unchanged:
    # they are the last draws of make_throw).
    for k, e in (("noise", "HK5_SENSE_NOISE"), ("lat", "HK5_SENSE_LAT"), ("drop", "HK5_SENSE_DROP")):
        if os.environ.get(e):
            v = float(os.environ[e])
            rg[k] = v if k == "drop" else (v, v)
    th = make_throw(seed, world.env, ranges=rg)
    o = run(world, th, params=params, policy=pol)
    o.pop("frames", None); o.pop("ap_log", None)
    o["throw"] = throw_summary(th)
    return o


def summary(rows):
    n = len(rows)
    causes = {}
    for r in rows:
        k = "success" if r["success"] else str(r["cause"])
        causes[k] = causes.get(k, 0) + 1
    def med(key, sel=lambda r: True):
        v = [r["diag"][key] for r in rows if sel(r) and r.get("diag") and r["diag"].get(key) is not None]
        return None if not v else round(float(np.median(v)), 2)
    fg = {}
    for r in rows:
        g = (r.get("diag") or {}).get("first_geom")
        fg[str(g)] = fg.get(str(g), 0) + 1
    b = lambda r: r["cause"] == "bounce"
    return {"n": n, "rate": causes.get("success", 0) / max(n, 1), "causes": causes,
            "first_geom": dict(sorted(fg.items(), key=lambda kv: -kv[1])[:10]),
            "median_lead_ms (first contact - fire)": round(float(np.median([r["lead_ms"] for r in rows if r["lead_ms"] is not None])), 1) if any(r["lead_ms"] is not None for r in rows) else None,
            "bounce: median t_sep ms": med("t_sep", b), "bounce: median v_in": med("v_in", b), "bounce: median v_out": med("v_out", b),
            "bounce: median vn_out": med("vn_out", b), "bounce: median mcp_first deg": med("mcp_first", b), "bounce: median mcp_sep deg": med("mcp_sep", b),
            "bounce: median touches": med("touches", b), "palm": palm_summary(rows)}


def palm_summary(rows):
    """Catch style: seat offset, palm contact and wrist flexion on held catches."""
    ok = [r["palm"] for r in rows if r["success"] and r.get("palm")]
    allc = [r["palm"] for r in rows if r.get("palm") and r.get("first_contact") is not None]
    if not allc:
        return None
    md = lambda v: None if not v else round(float(np.median(v)), 1)
    return {"catches": len(ok), "catch: median seat_mm": md([p["seat_mm"] for p in ok]),
            "catch: palm_end": sum(p["palm_end"] for p in ok),
            "catch: median wflex_max_deg": md([p["wflex_max_deg"] for p in ok]),
            "catch: median wflex_end_deg": md([p["wflex_end_deg"] for p in ok]),
            "catch: median wfx_peak_n": md([p["wfx_peak_n"] for p in ok]),
            "touched: median wflex_max_deg": md([p["wflex_max_deg"] for p in allc]),
            "touched: wflex_max > 60 deg": sum(p["wflex_max_deg"] > 60 for p in allc), "touched": len(allc)}


def main():
    from .catch import PDEF, PNAMES
    from .episode import World
    from .pool import Pool
    name, src = sys.argv[1], sys.argv[2]
    n = int(sys.argv[3]) if len(sys.argv) > 3 else 200
    seed0 = int(float(sys.argv[4])) if len(sys.argv) > 4 else 60_000_000
    assert seed0 + n < 100_000_000, "training seeds only"
    j = json.load(open(src))
    pol = src if j.get("kind") == "policy" else None
    params = None if pol else [float(j["params"].get(k, dflt)) for k, dflt in zip(PNAMES, PDEF)]
    World()  # build the tables once in this process (workers then load them)
    pool = Pool(int(os.environ.get("HK5_WORKERS", "6")))
    t0 = time.time()
    rows = pool.map(job, [(seed0 + i, params, pol) for i in range(n)], chunksize=4)
    pool.close()
    s = summary(rows)
    s["s"] = round(time.time() - t0, 1)
    out = os.path.join(RUNS, "train_diag", f"{name}.json")
    os.makedirs(os.path.dirname(out), exist_ok=True)
    json.dump({"summary": s, "rows": rows}, open(out, "w"))
    print(name, json.dumps(s), flush=True)


if __name__ == "__main__":
    main()
