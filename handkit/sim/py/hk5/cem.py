"""Cross-entropy search over the 15 controller parameters (no observation): the human-synergy
baseline the policy starts from. Writes runs/cem/<name>.json each iteration (resumable)."""
from __future__ import annotations

import json
import os
import sys
import time

import numpy as np

from .catch import NPAR, PDEF, PNAMES, params_from_unit, unit_from_params
from .params import RUNS
from .pool import Pool, episode_job


OBJ = os.environ.get("HK5_OBJ", "catch")
SEAT_MM = 30.0  # ball centre this far off the seat axis scores zero seat credit
WRIST_OK_DEG = 45.0  # wrist flexion (either way) free of penalty during the catch
WRIST_BAD_DEG = 45.0  # flexion past WRIST_OK_DEG at which the penalty reaches 1


def palm_seat_score(r):
    pm = r.get("palm")
    if not pm or r["first_contact"] is None:
        return 0.0
    held = min(r["held_s"], 1.0)
    return held * float(pm["palm_end"]) * max(0.0, 1.0 - pm["seat_mm"] / SEAT_MM)


def wrist_penalty(r):
    pm = r.get("palm")
    if not pm or r["first_contact"] is None:
        return 0.0
    return min(1.0, max(0.0, (pm["wflex_max_deg"] - WRIST_OK_DEG) / WRIST_BAD_DEG))


def main():
    name = sys.argv[1] if len(sys.argv) > 1 else "base"
    iters = int(sys.argv[2]) if len(sys.argv) > 2 else 10
    pop = int(sys.argv[3]) if len(sys.argv) > 3 else 32
    neps = int(sys.argv[4]) if len(sys.argv) > 4 else 48
    stage = sys.argv[5] if len(sys.argv) > 5 else "full"
    init = sys.argv[6] if len(sys.argv) > 6 else None
    out = os.path.join(RUNS, "cem", f"{name}.json")
    os.makedirs(os.path.dirname(out), exist_ok=True)
    mu = unit_from_params(PDEF)
    sd = np.full(NPAR, 0.25)
    if init:  # start from another run's mean (curriculum)
        st0 = json.load(open(os.path.join(RUNS, "cem", f"{init}.json")))
        mu = unit_from_params(np.array([st0["params"].get(k, d) for k, d in zip(PNAMES, PDEF)]))
        sd = np.full(NPAR, 0.12)
    log = []
    start = 0
    if os.path.exists(out):
        st = json.load(open(out))
        mu, sd, log, start = np.array(st["mu"]), np.array(st["sd"]), st["log"], st["iter"] + 1
    pool = Pool(int(os.environ.get("HK5_WORKERS", "7")))
    rng = np.random.default_rng(1234 + start)
    for it in range(start, iters):
        t0 = time.time()
        cands = np.clip(mu + sd * rng.normal(size=(pop, NPAR)), 0, 1)
        cands[0] = mu
        seeds = [int(x) for x in rng.integers(0, 10**8, neps)]  # training seeds < 1e8
        jobs = [(s, params_from_unit(c).tolist(), None, stage) for c in cands for s in seeds]
        res = pool.map(episode_job, jobs, chunksize=4)
        score = np.array([np.mean([r["success"] for r in res[i * neps:(i + 1) * neps]]) for i in range(pop)])
        # Shaping for ties: longer holds count a little.
        held = np.array([np.mean([min(r["held_s"], 1.0) for r in res[i * neps:(i + 1) * neps]]) for i in range(pop)])
        f = score + 0.5 * held
        if OBJ == "palm":
            # Palm catch (2026-11-28): a held ball counts more when it ends seated in the palm
            # seat with the palm touching it, and extreme wrist flexion costs, so the search
            # prefers a palm catch over a fingertip claw with the wrist bent near its stop.
            seat = np.array([np.mean([palm_seat_score(r) for r in res[i * neps:(i + 1) * neps]]) for i in range(pop)])
            wpen = np.array([np.mean([wrist_penalty(r) for r in res[i * neps:(i + 1) * neps]]) for i in range(pop)])
            f = f + 0.5 * seat - 0.5 * wpen
        el = np.argsort(-f)[: max(4, pop // 4)]
        mu = 0.7 * cands[el].mean(0) + 0.3 * mu
        sd = np.maximum(0.7 * cands[el].std(0) + 0.3 * sd, 0.03)
        causes = {}
        for r in res:
            causes[str(r["cause"])] = causes.get(str(r["cause"]), 0) + 1
        log.append({"iter": it, "best": float(score.max()), "mean": float(score.mean()), "mu_score": float(score[0]), "held": float(held.max()), "obj": OBJ, "causes": causes, "s": time.time() - t0})
        print(json.dumps(log[-1]), flush=True)
        json.dump({"mu": mu.tolist(), "sd": sd.tolist(), "params": dict(zip(PNAMES, params_from_unit(mu).tolist())), "log": log, "iter": it}, open(out, "w"), indent=1)
    pool.close()


if __name__ == "__main__":
    main()
