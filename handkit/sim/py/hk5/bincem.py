"""Cross-entropy search per policy cell (policy.cells): throws drawn inside the cell's diameter,
speed and mass ranges (everything else at the full SPEC 4T randomisation), starting from a
global search's mean. Resumable per cell (runs/cem/<name>/cell_XX.json). Writes the policy
file runs/cem/<name>/policy.json when every cell is done.

    python -m hk5.bincem <name> <init_cem_name> [iters pop neps]
"""
from __future__ import annotations

import json
import os
import sys
import time

import numpy as np

from .catch import NPAR, PDEF, PNAMES, params_from_unit, unit_from_params
from .params import RUNS
from .policy import cells
from .pool import Pool


def cell_job(world, payload):
    from .episode import run
    from .throws import make_throw
    seed, params, ranges = payload
    th = make_throw(seed, world.env, ranges=ranges)
    o = run(world, th, params=params)
    return {"success": o["success"], "held_s": o["held_s"], "cause": o["cause"]}


def main():
    name, init = sys.argv[1], sys.argv[2]
    iters = int(sys.argv[3]) if len(sys.argv) > 3 else 12
    pop = int(sys.argv[4]) if len(sys.argv) > 4 else 16
    neps = int(sys.argv[5]) if len(sys.argv) > 5 else 24
    d = os.path.join(RUNS, "cem", name)
    os.makedirs(d, exist_ok=True)
    st0 = json.load(open(os.path.join(RUNS, "cem", f"{init}.json")))
    mu0 = unit_from_params(np.array([st0["params"].get(k, x) for k, x in zip(PNAMES, PDEF)]))
    pool = Pool(int(os.environ.get("HK5_WORKERS", "7")))
    out_cells = []
    for ci, (dr, vr, mr) in enumerate(cells()):
        path = os.path.join(d, f"cell_{ci:02d}.json")
        ranges = {"D": dr, "speed": vr, "mass": mr}
        mu, sd, log, start = mu0.copy(), np.full(NPAR, 0.12), [], 0
        if os.path.exists(path):
            st = json.load(open(path))
            mu, sd, log, start = np.array(st["mu"]), np.array(st["sd"]), st["log"], st["iter"] + 1
        rng = np.random.default_rng(777 + 100 * ci + start)
        best_mu_score = max([x["mu_score"] for x in log], default=-1)
        for it in range(start, iters):
            t0 = time.time()
            cands = np.clip(mu + sd * rng.normal(size=(pop, NPAR)), 0, 1)
            cands[0] = mu
            seeds = [int(x) for x in rng.integers(0, 10**8, neps)]
            res = pool.map(cell_job, [(s, params_from_unit(c).tolist(), ranges) for c in cands for s in seeds], chunksize=4)
            score = np.array([np.mean([r["success"] for r in res[i * neps:(i + 1) * neps]]) for i in range(pop)])
            held = np.array([np.mean([min(r["held_s"], 1.0) for r in res[i * neps:(i + 1) * neps]]) for i in range(pop)])
            f = score + 0.5 * held
            el = np.argsort(-f)[: max(4, pop // 4)]
            mu = 0.7 * cands[el].mean(0) + 0.3 * mu
            sd = np.maximum(0.7 * cands[el].std(0) + 0.3 * sd, 0.03)
            log.append({"iter": it, "best": float(score.max()), "mean": float(score.mean()), "mu_score": float(score[0]), "s": round(time.time() - t0, 1)})
            print(json.dumps({"cell": ci, **log[-1]}), flush=True)
            json.dump({"cell": ci, "ranges": ranges, "mu": mu.tolist(), "sd": sd.tolist(),
                       "params": dict(zip(PNAMES, params_from_unit(mu).tolist())), "log": log, "iter": it}, open(path, "w"), indent=1)
        st = json.load(open(path))
        out_cells.append({"cell": ci, "ranges": ranges, "params": st["params"], "train_rate_last": st["log"][-1]["mu_score"]})
    json.dump({"kind": "policy", "init": init, "cells": out_cells}, open(os.path.join(d, "policy.json"), "w"), indent=1)
    pool.close()


if __name__ == "__main__":
    main()
