"""Process pool: one World per worker process (at most 8 processes, shared machine)."""
from __future__ import annotations

import multiprocessing as mp
import os

_W = None


def _init():
    global _W
    os.environ.setdefault("OMP_NUM_THREADS", "1")
    from .episode import World
    _W = World()


def _job(args):
    fn, payload = args
    return fn(_W, payload)


class Pool:
    def __init__(self, n=8):
        self.n = min(n, 8)
        ctx = mp.get_context("spawn")
        self.p = ctx.Pool(self.n, initializer=_init)

    def map(self, fn, payloads, chunksize=1):
        return self.p.map(_job, [(fn, x) for x in payloads], chunksize=chunksize)

    def imap(self, fn, payloads, chunksize=1):
        return self.p.imap_unordered(_job, [(fn, x) for x in payloads], chunksize=chunksize)

    def close(self):
        self.p.close()
        self.p.join()


def episode_job(world, payload):
    """payload: (seed, params or None, overrides dict, policy weights or None)."""
    import dataclasses
    from .episode import run
    from .throws import STAGES, make_throw
    seed, params, over = payload[:3]
    stage = payload[3] if len(payload) > 3 else "full"
    th = make_throw(seed, world.env, ranges=STAGES[stage])
    if over:
        th = dataclasses.replace(th, **over)
    o = run(world, th, params=params)
    o.pop("frames", None)
    o["throw"] = throw_summary(th)
    return o


def throw_summary(th):
    return {"D": th.D, "mass": th.mass, "e_ball": th.e_ball, "mu": th.mu, "speed": th.speed, "spin_rps": th.spin_rps,
            "cone_deg": th.cone_deg, "aim_mm": th.aim_mm, "latency": th.latency, "noise": th.noise, "t_pre": th.t_pre,
            "k_tendon": th.k_tendon, "strength_min": min(th.strength), "pose": list(th.pose)}
