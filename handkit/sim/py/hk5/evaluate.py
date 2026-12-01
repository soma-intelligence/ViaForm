"""Held-out evaluation (SPEC 4T pass criterion): distinct throws from seeds >= 1e9 (training
uses seeds < 1e8), full randomisation, each catch held >= 1 s, penetration within the pad's
compression, no floating contact. Resumable: one JSONL file per chunk of 1,000 throws in
runs/eval/<name>/; a crash or a stop resumes at the first missing chunk.

    python -m hk5.evaluate <name> <params.json> <max_throws> [--fw] [--target-success N]

`params.json`: a runs/cem/*.json (its "params") or a policy file (see policy.py).
"""
from __future__ import annotations

import json
import os
import sys
import time

import numpy as np

from .params import RUNS

SEED0 = 1_000_000_000
CHUNK = 1000

_FW = None


def compact(o):
    th = o["throw"]
    keep = ("seed", "success", "cause", "held_s", "lead_ms", "pen_max_mm", "pen_excess_mm", "pen_ratio", "floating",
            "give_mm", "peak_force_n", "ap_at_fire", "ap_max", "ap_max_before_ms", "plan_miss_mm", "e_contact", "fw_faults", "diag", "palm")
    r = {k: o.get(k) for k in keep}
    for k, v in r.items():
        if isinstance(v, float):
            r[k] = round(v, 4)
    r["throw"] = {k: (round(v, 5) if isinstance(v, float) else v) for k, v in th.items() if k != "pose"}
    r["pose_deg"] = [round(float(np.degrees(x)), 1) for x in th["pose"]]
    return r


def eval_job(world, payload):
    global _FW
    from .episode import run
    from .pool import throw_summary
    from .throws import make_throw
    seed, params, use_fw, policy_path = payload
    pol = None
    if policy_path:
        from .policy import load_policy
        pol = load_policy(policy_path)
    fw = None
    if use_fw:
        if _FW is None:
            from .fwloop import FwHand
            _FW = FwHand()
        fw = _FW
    th = make_throw(seed, world.env)
    o = run(world, th, params=params, policy=pol, fw=fw)
    o.pop("frames", None)
    if fw is not None:
        o["fw_faults"] = fw.faults()
    o["throw"] = throw_summary(th)
    return compact(o)


def main():
    from .catch import PDEF, PNAMES
    from .pool import Pool
    name = sys.argv[1]
    src = sys.argv[2]
    max_throws = int(sys.argv[3])
    use_fw = "--fw" in sys.argv
    target = None
    if "--target-success" in sys.argv:
        target = int(sys.argv[sys.argv.index("--target-success") + 1])
    seed0 = SEED0 + (500_000_000 if use_fw else 0)
    j = json.load(open(src))
    policy_path = src if j.get("kind") == "policy" else None
    params = None
    if policy_path is None:
        params = [float(j["params"].get(k, d)) for k, d in zip(PNAMES, PDEF)]
    out = os.path.join(RUNS, "eval", name)
    os.makedirs(out, exist_ok=True)
    json.dump({"src": os.path.abspath(src), "fw": use_fw, "seed0": seed0, "chunk": CHUNK, "max_throws": max_throws,
               "target_success": target}, open(os.path.join(out, "meta.json"), "w"), indent=1)
    pool = Pool(int(os.environ.get("HK5_WORKERS", "7")))
    nsucc = 0
    ntot = 0
    for c in range(max_throws // CHUNK):
        path = os.path.join(out, f"c_{c:05d}.jsonl")
        if os.path.exists(path):
            rows = [json.loads(x) for x in open(path)]
        else:
            t0 = time.time()
            seeds = [seed0 + c * CHUNK + i for i in range(CHUNK)]
            rows = pool.map(eval_job, [(s, params, use_fw, policy_path) for s in seeds], chunksize=8)
            tmp = path + ".tmp"
            with open(tmp, "w") as f:
                for r in rows:
                    f.write(json.dumps(r) + "\n")
            os.replace(tmp, path)
            print(json.dumps({"chunk": c, "rate": float(np.mean([r["success"] for r in rows])), "s": round(time.time() - t0, 1)}), flush=True)
        nsucc += sum(r["success"] for r in rows)
        ntot += len(rows)
        if target is not None and nsucc >= target:
            break
    print(json.dumps({"done": True, "throws": ntot, "successes": nsucc, "rate": nsucc / max(ntot, 1)}), flush=True)
    pool.close()


if __name__ == "__main__":
    main()
