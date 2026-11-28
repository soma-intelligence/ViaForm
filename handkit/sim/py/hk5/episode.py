"""One catch episode in MuJoCo: throw, sensing, controller, success and contact truth."""
from __future__ import annotations

import math
import time

import mujoco
import numpy as np

from . import contact
from .catch import Controller, Preshape, PDEF, aperture
from .plant import CTRL_DT, NU, Plant, U
from .throws import Envelope, Throw, aero_accel, make_throw

HOLD_S = 1.0


class World:
    """A plant + envelope + preshape table, reused across episodes in one process."""

    def __init__(self):
        self.plant = Plant()
        self.env = Envelope(self.plant)
        self.pre = Preshape(self.plant)


def ball_aero(plant, th):
    m, d = plant.m, plant.d
    bb = plant.ball_body
    R = th.D / 2
    mass = th.mass

    def ext(pl):
        v = d.qvel[pl.ball_v:pl.ball_v + 3]
        wl = d.qvel[pl.ball_v + 3:pl.ball_v + 6]
        Rm = d.xmat[bb].reshape(3, 3)
        w = Rm @ wl
        a = aero_accel(np.array(v), w, R, mass)
        a[2] += 9.81  # gravity is MuJoCo's own
        d.xfrc_applied[bb, :3] = mass * a
    return ext


def run(world: World, th: Throw, params=None, policy=None, record=False, fw=None, max_after=HOLD_S + 0.25):
    """Run one episode. `policy(obs) -> params` is called once at decision time; `fw` is an
    optional firmware bridge (fwloop.FwHand) that replaces the direct muscle commands."""
    p = world.plant
    rng = np.random.default_rng(th.seed ^ 0x5EED)
    contact.set_timestep(p, th.mass)
    p.reset()
    info = contact.configure(p, th.D / 2, th.mass, th.e_ball, th.mu, th.inertia_k)
    # Throws draw 11 unit strengths (their seeds predate TAB): TAB runs at nominal strength.
    p.strength = np.array(list(th.strength) + [1.0] * (len(p.strength) - len(th.strength)))
    p.scale_stiffness(th.k_tendon)
    d = p.d
    q0 = p.ball_q
    d.qpos[q0:q0 + 3] = th.p0
    d.qpos[q0 + 3:q0 + 7] = [1, 0, 0, 0]
    d.qvel[p.ball_v:p.ball_v + 3] = th.v0
    d.qvel[p.ball_v + 3:p.ball_v + 6] = th.w  # body frame = world frame at identity orientation
    mujoco.mj_forward(p.m, d)
    ctl = Controller(p, world.env, world.pre, th, params if params is not None else PDEF, rng, policy=policy)
    if fw is not None:
        fw.attach(p, ctl, th)
    ext = ball_aero(p, th)
    allow = p.allow
    t_end = th.t_pre + 0.8
    first = None
    last_contact = None
    pen_excess = 0.0
    pen_max = 0.0
    pen_ratio = 0.0
    floating = 0
    lost_after = None
    n_contact_ticks = 0
    on_floor = False
    cup0 = None
    give = []
    contact_geoms = set()
    rec = [] if record else None
    peak_force = 0.0
    rebound_v = 0.0
    t = 0.0
    contacts = []
    t_wall = time.time()
    # Bounce diagnostics (2026-11-27): first touch, first separation, the finger state then.
    diag = {"first_geom": None, "v_in": None, "vn_in": None, "t_sep": None, "v_out": None, "vn_out": None,
            "mcp_first": None, "mcp_sep": None, "touches": 0, "ball_palm_first": None}
    in_contact = False
    def palm_n():
        return -d.xmat[p.palm_body].reshape(3, 3)[:, 1]
    while True:
        bp = d.qpos[q0:q0 + 3].copy()
        visible = first is None or t < first  # the camera loses the ball inside the hand
        ctl.perceive(t, bp, visible)
        cmd = ctl.control(t, bool(contacts))
        if fw is not None:
            cmd = fw.tick(t, cmd, contacts)
        p.step(cmd, ext)
        t = p.t
        contacts = p.ball_contacts()
        if contacts and not in_contact:
            diag["touches"] += 1
        if not contacts and in_contact and diag["t_sep"] is None:
            pv = np.zeros(6)
            mujoco.mj_objectVelocity(p.m, d, mujoco.mjtObj.mjOBJ_BODY, p.palm_body, pv, 0)
            vv = d.qvel[p.ball_v:p.ball_v + 3] - pv[3:]
            diag["t_sep"] = (t - first) * 1000
            diag["v_out"] = float(np.linalg.norm(vv))
            diag["vn_out"] = float(np.dot(vv, palm_n()))
            diag["mcp_sep"] = float(np.mean([p.q(f"{f}_mcp") for f in ("index", "middle", "ring", "little")]) * 57.2958)
        in_contact = bool(contacts)
        if contacts:
            n_contact_ticks += 1
            last_contact = t
            if first is None:
                first = t
                cup0 = d.site_xpos[p.cup_site].copy()
                vin = d.qvel[p.ball_v:p.ball_v + 3].copy()
                vhat = vin / max(np.linalg.norm(vin), 1e-6)
                gbest = max(contacts, key=lambda c: c[2])[0]
                diag["first_geom"] = p.m.geom(gbest).name.rsplit("_", 1)[0]
                diag["v_in"] = float(np.linalg.norm(vin))
                diag["vn_in"] = float(np.dot(vin, palm_n()))
                diag["mcp_first"] = float(np.mean([p.q(f"{f}_mcp") for f in ("index", "middle", "ring", "little")]) * 57.2958)
                rel = d.xmat[p.palm_body].reshape(3, 3).T @ (bp - d.xpos[p.palm_body])
                diag["ball_palm_first"] = [round(float(x) * 1000, 1) for x in rel]
                t_end = first + max_after
            for g, dist, fn, pos in contacts:
                contact_geoms.add(int(g))
                pen = -dist
                pen_max = max(pen_max, pen)
                pen_excess = max(pen_excess, pen - allow[g])
                pen_ratio = max(pen_ratio, pen / max(allow[g], 1e-6))
                peak_force = max(peak_force, fn)
                if fn > 0.01 and dist > 1e-4:
                    floating += 1
        if first is not None and t - first <= 0.12:
            give.append(float(np.dot(d.site_xpos[p.cup_site] - cup0, vhat)))
            if not contacts:
                rebound_v = max(rebound_v, float(np.linalg.norm(d.qvel[p.ball_v:p.ball_v + 3] - 0)))
        if p.ball_on_floor() or bp[2] < 0.05:
            on_floor = True
            break
        if first is None and t > th.t_pre + 0.35:
            break  # never touched
        if first is not None and not contacts and t - last_contact > 0.15:
            lost_after = last_contact - first
            break
        if rec is not None and int(round(t * 1000)) % 2 == 0:
            rec.append(snapshot(p, t, contacts, cmd))
        if t >= t_end:
            break
    # Outcome.
    success = False
    cause = None
    held = 0.0 if first is None else (last_contact - first)
    if first is None:
        cause = "miss"
    elif on_floor:
        cause = "bounce" if held < 0.1 else "drop"
    elif lost_after is not None:
        cause = "bounce" if lost_after < 0.1 else "drop"
    else:
        rel = np.linalg.norm(d.qpos[q0:q0 + 3] - d.site_xpos[p.cup_site])
        vrel = np.linalg.norm(d.qvel[p.ball_v:p.ball_v + 3])
        if held >= HOLD_S - 1e-9 and contacts and rel < th.D / 2 + 0.08 and vrel < 0.3:
            success = True
        else:
            cause = "slip"
    if success and pen_excess > 0:
        success = False
        cause = "penetration"
    if success and floating > 0:
        success = False
        cause = "floating"
    out = {
        "seed": th.seed, "success": success, "cause": cause, "held_s": held,
        "first_contact": first, "t_c_pred": ctl.t_c, "fired": ctl.fired,
        "lead_ms": None if (first is None or ctl.fired is None) else (first - ctl.fired) * 1000,
        "pen_max_mm": pen_max * 1000, "pen_excess_mm": pen_excess * 1000, "pen_ratio": pen_ratio, "floating": floating,
        "give_mm": (max(give) * 1000 if give else 0.0), "peak_force_n": peak_force,
        "geoms": sorted(p.m.geom(g).name for g in contact_geoms),
        "plan_miss_mm": None if ctl.plan is None else ctl.plan[1] * 1000, "align": None if ctl.plan is None else float(ctl.plan[2]),
        "ap_at_fire": None, "ap_max": None, "ap_max_before_ms": None,
        "obs": None if ctl.obs is None else ctl.obs.tolist(), "params": [float(ctl.par[k]) for k in ctl.par],
        "wall_s": time.time() - t_wall, "e_contact": info["e_contact"], "diag": diag,
    }
    if ctl.ap_log:
        a = np.array(ctl.ap_log)
        if ctl.fired is not None:
            k = np.searchsorted(a[:, 0], ctl.fired)
            if 0 < k < len(a):
                out["ap_at_fire"] = a[k, 1] / th.D
                pre = a[:k]
                i = int(np.argmax(pre[:, 1]))
                out["ap_max"] = pre[i, 1] / th.D
                if first is not None:
                    out["ap_max_before_ms"] = (first - pre[i, 0]) * 1000
    if record:
        out["frames"] = rec
        out["ap_log"] = ctl.ap_log
    return out


def snapshot(p, t, contacts, cmd):
    d, m = p.d, p.m
    T, Tu = p.tensions()
    return {
        "t": round(t, 4),
        "xpos": d.xpos[1:].round(6).tolist(),
        "xquat": d.xquat[1:].round(6).tolist(),
        "unit_x_mm": (p.unit_x() * 1000).round(4).tolist(),
        "unit_force_n": p.last_force.round(3).tolist(),
        "motor_current_a": p.last_current.round(3).tolist(),
        "tendon_tension_n": T.round(3).tolist(),
        "contacts": [{"geom": m.geom(g).name, "dist_mm": round(dist * 1000, 4), "fn_n": round(fn, 4), "pos": pos.round(6).tolist()} for g, dist, fn, pos in contacts],
        "ball": {"pos": d.qpos[p.ball_q:p.ball_q + 3].round(6).tolist(), "quat": d.qpos[p.ball_q + 3:p.ball_q + 7].round(6).tolist(), "vel": d.qvel[p.ball_v:p.ball_v + 6].round(5).tolist()},
        "contact_truth": contact_truth(p, contacts),
    }


def contact_truth(p, contacts):
    """Per-frame contact truth for the renders: the nearest hand geom's signed distance to the
    ball (gap > 0, penetration < 0, mm), the pad's allowed compression, and whether any contact
    carries force across a gap (floating)."""
    m, d = p.m, p.d
    ft = np.zeros(6)
    best = (1e9, None)
    for g in p.hand_geoms:
        dist = mujoco.mj_geomDistance(m, d, p.ball_geom, g, 0.05, ft)
        if dist < best[0]:
            best = (dist, g)
    dist, g = best
    return {
        "nearest_geom": None if g is None else m.geom(g).name,
        "signed_gap_mm": None if g is None else round(float(dist) * 1000, 4),
        "allowed_compression_mm": None if g is None else round(float(p.allow[g]) * 1000, 4),
        "floating": any(fn > 0.01 and dist_ > 1e-4 for _, dist_, fn, _ in contacts),
    }
