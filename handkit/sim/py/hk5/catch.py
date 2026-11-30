"""Human-like catch controller (the "human synergy" layer) over the 12 muscle units.

Phases, as in a human one-handed catch (hk5.human):
  1. track: the camera sees the ball (latency, noise), the estimator (BallFit, or the EKF
     with HK5_EST=ekf) predicts its path;
  2. intercept: the wrist (WFX, WDV) and pronation (PRO) move the cup onto the predicted path
     with the palm facing the ball, re-planned on every new estimate until `freeze` before
     contact (prospective control);
  3. preshape: the fingers and thumb open to an aperture of `ap` ball diameters;
  4. close: flexors (FDP, FPL, OPP) switch to force mode `lead` ms before the predicted
     contact, the extensors pay out;
  5. give: wrist and pronation impedance drop to `give` of nominal for `soft` ms around
     contact, the cup moving with the ball (`retreat` m/s along its path);
  6. hold: flexor force `hold`, wrist rotates the palm up (`cradle`) to carry the ball.

The 12 parameters are the policy's action (train.py), with these human defaults.
"""
from __future__ import annotations

import math
import os

import numpy as np

from .params import DEG, FINGERS, RUNS, UNITS
from .plant import CTRL_DT, NU, U, Cmd
from .vision import BallEKF, BallFit, Camera

# Trajectory estimator (perception study, 2026-11-29): the batch ballistic fit BallFit is the
# default since 2026-11-29; HK5_EST=ekf returns the earlier BallEKF (and, unless HK5_ROLL is
# set, its fixed freeze), the reference of every result before that date.
EST = os.environ.get("HK5_EST", "fit")
if EST not in ("fit", "ekf"):
    raise ValueError(f"HK5_EST={EST!r}: expected fit or ekf")
# Plan freeze before the predicted contact; rolling freeze (ROLL=1: t_c follows the newest
# estimate after the freeze, pose kept; ROLL=2: plus one bounded pose step). Default 1 with
# BallFit, 0 with the EKF.
FREEZE_S = float(os.environ.get("HK5_FREEZE_S", "0.06"))
ROLL = int(os.environ.get("HK5_ROLL", "1" if EST == "fit" else "0"))
ROLL_STEP = float(os.environ.get("HK5_ROLL_STEP", "0.05"))

# name: (lo, hi, start value: the best oracle grid of 2026-11-27 after the friction fix)
PARAMS = [
    ("lead_ms", 0.0, 60.0, 30.0),
    ("mcp_deg", -5.0, 70.0, 30.0),
    ("close", 0.05, 1.0, 1.0),
    ("hold", 0.05, 0.9, 0.3),
    ("thumb", 0.05, 1.0, 0.4),
    ("give", 0.05, 1.0, 0.3),
    ("soft_ms", 20.0, 250.0, 90.0),
    ("retreat", 0.0, 0.8, 0.25),
    ("depth_mm", -12.0, 12.0, 0.0),
    ("cradle_deg", 0.0, 55.0, 35.0),
    ("edc", 3.0, 16.0, 8.0),
    ("opp", 0.0, 1.0, 1.0),
    ("height_mm", -15.0, 30.0, 25.0),
    ("ramp_ms", 0.0, 80.0, 35.0),
    ("thumb_lag_ms", -60.0, 140.0, 40.0),
    ("opp_frac", 0.0, 1.0, 0.3),
    ("epl_close", 0.5, 12.0, 1.0),
    # Closure speed limit at the tendon, m/s: the flexors close on a speed-limited reference
    # and press with the force cap only once the finger stops on the ball (fast R5 motors at
    # full force slam the fingertips into the ball and swat it out, 2026-11-27).
    ("vclose", 0.1, 2.0, 1.5),
    # TAB (second thumb axis): CMC abduction held in the preshape (negative swings the thumb
    # out beside the palm) and the abduction it moves to as the thumb closes.
    ("tab_pre_deg", -65.0, 20.0, -45.0),
    ("tab_close_deg", -65.0, 20.0, 0.0),
    # Palm-frame radial offset of the aim point from the throws' catch point (mm, + radial):
    # the CAD seat is 19 mm ulnar of the palm centre, so the old ulnar rule (catch_ulnar, made
    # for the flat placeholder palm) puts the ball beside the seat; 2026-11-27 mesh pass.
    ("ulnar_mm", -15.0, 25.0, 0.0),
    # Palm catch (2026-11-28): weight of a planner cost on wrist flexion past WRIST_FREE, so
    # the intercept turns the forearm (pronation) and keeps the wrist near neutral instead of
    # flexing it toward 70 deg (a fingertip claw with the ball off the seat). 0 = old planner.
    ("neutral", 0.0, 3.0, 0.0),
    # Wrist budget (2026-11-28): the finger flexors (FDP x4, FPL) cross the wrist palmar at
    # about 11 to 19 mm, so a full grip puts 3 to 5 N m of flexion on a wrist whose WFX unit
    # gives 1.1 N m (91 N on 12 mm): the wrist then collapses onto its 70 deg flexion stop
    # and the hand ends in a fingertip claw. The flexor force commands are scaled so their
    # wrist moment stays under `wbudget` x the WFX capacity. 6 = no cap (the old controller).
    ("wbudget", 0.3, 6.0, 6.0),
]
PNAMES = [p[0] for p in PARAMS]
PLO = np.array([p[1] for p in PARAMS])
PHI = np.array([p[2] for p in PARAMS])
PDEF = np.array([p[3] for p in PARAMS])
NPAR = len(PARAMS)

FDP = [U[f"FDP{i}"] for i in range(2, 6)]
KP_POS = 20000.0
KP_WRIST = 150000.0
OPP_RANGE = 0.022
OPP_TONE = 6.0  # N, thumb opposition tone in the preshape at opp = 1
FDP_PRE_RANGE = 0.020
WRIST_VMAX = 5.0  # rad/s (about 290 deg/s)
WRIST_AMAX = 150.0  # rad/s^2
FDP_TAUT = 1.0  # N
WRIST_FREE = 30 * DEG  # wrist flexion (either way) the palm-catch planner cost leaves free
WRIST_SCALE = 0.35  # rad of flexion past WRIST_FREE worth one unit of planner cost x neutral
FDP_TONE = 2.5  # N, flexor tone in the preshape (tendon kept taut)


def unit_from_params(p):
    return (np.asarray(p) - PLO) / (PHI - PLO)


def params_from_unit(u):
    return PLO + np.clip(u, 0, 1) * (PHI - PLO)


class Preshape:
    """Aperture table: thumb-to-fingers aperture (m) against finger preshape excursion s and
    thumb opposition o, from quasi-static runs of the full model (cached)."""

    S = np.linspace(0.0, FDP_PRE_RANGE, 9)
    O = np.array([0.0, 1.0])

    def __init__(self, plant):
        # Keyed by the model text: a CAD or parameter change rebuilds the table (a stale table
        # cost a whole training run on 2026-11-27 when the R5 CAD landed).
        import hashlib
        key = hashlib.sha1(plant.xml.encode()).hexdigest()[:10]
        path = os.path.join(RUNS, f"preshape_table_{key}.npz")
        if os.path.exists(path):
            z = np.load(path)
            self.A = z["A"]
            self.joints = z["joints"]
            return
        A = np.zeros((len(self.S), len(self.O)))
        J = np.zeros((len(self.S), len(self.O), 8))
        for i, s in enumerate(self.S):
            for j, o in enumerate(self.O):
                plant.reset()
                x = np.zeros(NU)
                x[FDP] = s
                kp = np.zeros(NU); kp[FDP] = KP_POS
                kd = 2 * np.sqrt(kp * plant.act.reflected_mass)
                x[U["TAB"]] = plant.hand.r_tab * PDEF[PNAMES.index("tab_pre_deg")] * DEG
                kp[U["TAB"]] = KP_WRIST; kd[U["TAB"]] = 2 * math.sqrt(KP_WRIST * plant.act.reflected_mass)
                ff = np.zeros(NU); ff[U["EDC"]] = 8.0; ff[U["EPL"]] = 4.0; ff[U["OPP"]] = o * OPP_TONE; ff[U["FPL"]] = 0.5
                for wj, uj in (("wrist_flex", "WFX"), ("wrist_dev", "WDV"), ("pro", "PRO")):
                    kp[U[uj]] = KP_WRIST; kd[U[uj]] = 2 * math.sqrt(KP_WRIST * plant.act.refl_u(U[uj]))
                for _ in range(350):
                    plant.step(Cmd(x=x, kp=kp, kd=kd, ff=ff))
                A[i, j] = aperture(plant)
                J[i, j] = [plant.q(n) for n in ("index_mcp", "index_pip", "middle_mcp", "middle_pip", "thumb_cmc_flex", "thumb_cmc_abd", "thumb_mcp", "thumb_ip")]
        self.A, self.joints = A, J
        os.makedirs(RUNS, exist_ok=True)
        np.savez(path, A=A, joints=J)

    def mcp_for(self, s, o):
        """Index MCP angle (rad) of the preshape at excursion s, thumb opposition o."""
        jf = np.clip(o * (len(self.O) - 1), 0, len(self.O) - 1)
        j0 = int(min(jf, len(self.O) - 2)); w = jf - j0
        col = self.joints[:, j0, 0] * (1 - w) + self.joints[:, j0 + 1, 0] * w
        return float(np.interp(s, self.S, col))

    def solve(self, target, o):
        """Finger excursion s for an aperture target at thumb opposition o (m)."""
        jf = np.clip(o * (len(self.O) - 1), 0, len(self.O) - 1)
        j0 = int(min(jf, len(self.O) - 2)); w = jf - j0
        col = self.A[:, j0] * (1 - w) + self.A[:, j0 + 1] * w
        # col decreases with s (fingers curl in); clamp to the table.
        if target >= col[0]:
            return 0.0
        if target <= col[-1]:
            return float(self.S[-1])
        for k in range(len(col) - 1):
            if col[k] >= target >= col[k + 1]:
                f = (col[k] - target) / max(col[k] - col[k + 1], 1e-9)
                return float(self.S[k] + f * (self.S[k + 1] - self.S[k]))
        return 0.0


def aperture(plant):
    """Thumb pad to the mean of the index and middle pads (m), SPEC 4T grip aperture."""
    x = plant.d.site_xpos
    t = x[plant.dist_tips[4]]
    f = 0.5 * (x[plant.dist_tips[0]] + x[plant.dist_tips[1]])
    return float(np.linalg.norm(t - f))


class Controller:
    def __init__(self, plant, env, pre: Preshape, throw, params, rng, policy=None):
        self.p = plant
        self.env = env
        self.pre = pre
        self.th = throw
        self.par = dict(zip(PNAMES, params))
        self.policy = policy
        self.rng = rng
        self.cam = Camera(throw, rng)
        self.D_est = throw.D * (1 + throw.d_est_err)
        self.ekf = (BallFit if EST == "fit" else BallEKF)(self.D_est, throw.noise)
        self.plan = None
        self.t_c = None
        self.fired = None
        self.frozen = False
        self.last_plan_t = -1
        self.target = np.zeros(3)  # pro, flex, dev
        self.decided = policy is None
        self.obs = None
        self.ap_log = []
        # subsampled envelope for planning
        sel = (np.isclose(np.mod(np.round(env.poses[:, 0] / DEG), 8), 0) & np.isclose(np.mod(np.round(env.poses[:, 2] / DEG), 8), 0))
        self.P_pose = env.poses[sel]
        self.P_cup = env.cup[sel]
        self.P_n = env.n[sel]
        self.P_z = env.zax[sel]
        self.P_x = np.cross(-self.P_n, self.P_z)
        # Elbow study (params.py elbow_*): the planning table is the fixed-elbow one turned
        # about the elbow axes through the pivot, one copy per elbow pose.
        self.ne = len(plant.elb_names) if os.environ.get("HK5_ELBOW_PLAN", "1") != "0" else 0
        self.n_el = len(plant.elb_names)
        h = plant.hand
        if self.n_el:
            rg = h.elbow_range_deg * DEG
            self.elb_lo = np.full(self.n_el, -rg)
            self.elb_hi = np.full(self.n_el, rg)
            T, Ie = h.elbow_tau, plant.elb_I
            g = np.abs(plant.d.qfrc_bias[plant.elb_v])
            self.elb_amax = np.maximum(0.6 * (T - g) / Ie, 1.0)
            self.elb_vmax = np.full(self.n_el, 0.85 * h.elbow_wmax_dps * DEG)
        if self.ne:
            E = np.array([0.0, 0.0, h.elbow_height])
            ge = np.linspace(-rg, rg, int(round(2 * h.elbow_range_deg / 10)) + 1)
            gh = np.linspace(-rg, rg, int(round(2 * h.elbow_range_deg / 15)) + 1) if self.ne == 2 else [0.0]
            if self.ne == 2:
                # Variant B: a 16 deg base grid (the refinement steps are continuous) so the
                # table stays about 40k poses.
                k2 = np.isclose(np.mod(np.round(self.P_pose[:, 0] / DEG), 16), 0) & np.isclose(np.mod(np.round(self.P_pose[:, 1] / DEG), 16), 0)
                self.P_pose, self.P_cup, self.P_n, self.P_z = self.P_pose[k2], self.P_cup[k2], self.P_n[k2], self.P_z[k2]
            poses, cups, ns, zs = [], [], [], []
            for hh in gh:
                ch, sh = math.cos(hh), math.sin(hh)
                Rh = np.array([[ch, -sh, 0], [sh, ch, 0], [0, 0, 1.0]])
                for ee in ge:
                    ce, se = math.cos(ee), math.sin(ee)
                    Rr = Rh @ np.array([[ce, 0, se], [0, 1.0, 0], [-se, 0, ce]])
                    ext = [ee] if self.ne == 1 else [ee, hh]
                    poses.append(np.hstack([self.P_pose, np.tile(ext, (len(self.P_pose), 1))]))
                    cups.append(E + (self.P_cup - E) @ Rr.T)
                    ns.append(self.P_n @ Rr.T)
                    zs.append(self.P_z @ Rr.T)
            self.P_pose = np.vstack(poses); self.P_cup = np.vstack(cups); self.P_n = np.vstack(ns); self.P_z = np.vstack(zs)
            self.P_x = np.cross(-self.P_n, self.P_z)
        self.nq = 3 + self.ne
        self.target = np.zeros(self.nq)
        import mujoco
        self.fk_d = mujoco.MjData(plant.m)
        self.cmd_x = np.zeros(NU)
        self.s_pre = 0.0
        self.o_pre = 0.0
        self.give_until = -1
        self.hold_from = None
        self.mcp_pre = None
        self.tgt_f = None
        self.x_fdp = np.zeros(4)
        self.x_fire = None  # unit spool positions when the closure fired
        b = getattr(plant, "builder", None)
        self.seat_cup = b is not None and getattr(b, "meshes", None) is not None and b.seat is not None

    # -- perception and planning ---------------------------------------------------------
    def perceive(self, t, ball_pos, visible):
        for ts, z in self.cam.sample(t, ball_pos, visible):
            self.ekf.update(ts, z)

    def aim_x(self):
        """Radial offset of the aim point from the cup site (m). On the CAD seat the cup site is
        the seat apex and the aim is the seat axis (plus `ulnar_mm`); on the placeholder palm
        the old ulnar placement rule (throws.catch_ulnar)."""
        from .throws import catch_ulnar
        base = 0.0 if self.seat_cup else catch_ulnar(self.D_est / 2)
        return base + self.par.get("ulnar_mm", 0.0) / 1000.0

    def aim_z(self):
        from .throws import catch_height
        base = 0.0 if self.seat_cup else catch_height(self.D_est / 2)
        return base + self.par["height_mm"] / 1000.0

    def replan(self, t):
        pr = self.ekf.predict(t, horizon=0.7)
        if pr is None:
            return
        ts, Pp, Vp = pr
        from .throws import catch_height, catch_ulnar
        R = self.D_est / 2 + self.par["depth_mm"] / 1000.0
        hgt = self.aim_z()
        C = self.P_cup + self.P_n * R + self.P_z * hgt + self.P_x * self.aim_x()
        # Distance of every catch point to every path sample (coarse, 8 ms).
        Ps = Pp[::2]; Vs = Vp[::2]; tss = ts[::2]
        dd = np.linalg.norm(C[:, None, :] - Ps[None, :, :], axis=2)
        k = np.argmin(dd, axis=1)
        dmin = dd[np.arange(len(C)), k]
        vhat = Vs[k] / np.maximum(np.linalg.norm(Vs[k], axis=1, keepdims=True), 1e-6)
        align = np.einsum("ij,ij->i", self.P_n, -vhat)
        cur = self.cur_q()
        dq = np.abs(self.P_pose - cur)
        t_move = dq[:, :3] / np.array([4.0, 5.0, 5.0])
        if self.ne:
            # Elbow: trapezoid move under its speed and acceleration limits.
            vm, am = self.elb_vmax[:self.ne], self.elb_amax[:self.ne]
            de = dq[:, 3:]
            te = np.where(de > vm * vm / am, de / vm + vm / am, 2 * np.sqrt(de / am))
            t_move = np.hstack([t_move, te])
        t_move = np.max(t_move, axis=1) + 0.03
        ttc = tss[k] - t
        late = np.maximum(0.0, t_move - ttc)
        stay = np.sum(((self.P_pose - (self.target if self.plan is not None else cur)) / 0.5) ** 2, axis=1)
        cost = (dmin / 0.01) ** 2 + (1 - align) / 0.01 + (late / 0.02) ** 2 + 0.3 * stay
        wn = self.par.get("neutral", 0.0)
        if wn > 0:
            cost = cost + wn * (np.maximum(0.0, np.abs(self.P_pose[:, 1]) - WRIST_FREE) / WRIST_SCALE) ** 2
        # Ball must still be ahead (not already past the catch point).
        cost[ttc < 0.005] += 1e6
        i = int(np.argmin(cost))
        # Continuous refinement of the grid pick (8 deg grid = 11 mm at the cup): a few
        # Gauss-Newton steps put the catch point on the predicted path, palm facing the ball.
        q, dm, al, tc = self.refine(self.P_pose[i].copy(), Pp, Vp, ts, R, hgt)
        self.plan = (i, dm, al, tc)
        self.target = q
        self.t_c = float(tc)
        self.v_c = Vs[k[i]].copy()
        # Retreat: the pose whose catch point lies further down the path (cup moving with
        # the ball), used from just before contact.
        kk = min(k[i] + 5, len(Ps) - 1)
        if self.par["retreat"] > 0:
            dpath = np.linalg.norm(C - Ps[kk], axis=1) + 0.5 * np.linalg.norm(self.P_pose - self.target, axis=1)
            self.retreat_target = self.P_pose[int(np.argmin(dpath))].copy()
            self.retreat_dt = float(tss[kk] - tss[k[i]])
        else:
            self.retreat_target = self.target
            self.retreat_dt = 1.0

    def cur_q(self):
        p = self.p
        q = [p.q("pro"), p.q("wrist_flex"), p.q("wrist_dev")]
        return np.array(q + [p.q(j) for j in p.elb_names[:self.ne]])

    def fk(self, q, R, hgt):
        import mujoco
        from .throws import catch_ulnar
        p = self.p
        d = self.fk_d
        d.qpos[p.qadr["pro"]], d.qpos[p.qadr["wrist_flex"]], d.qpos[p.qadr["wrist_dev"]] = q[:3]
        for k, j in enumerate(p.elb_names[:self.ne]):
            d.qpos[p.qadr[j]] = q[3 + k]
        mujoco.mj_kinematics(p.m, d)
        Rm = d.xmat[p.palm_body].reshape(3, 3)
        n = -Rm[:, 1]
        z = Rm[:, 2]
        x = np.cross(-n, z)
        return d.site_xpos[p.cup_site] + n * R + z * hgt + x * self.aim_x(), n

    def refine(self, q, Pp, Vp, ts, R, hgt, iters=3):
        lo = np.array([self.env.pro[0], self.env.flex[0], self.env.dev[0]] + list(self.elb_lo[:self.ne] if self.ne else []))
        hi = np.array([self.env.pro[-1], self.env.flex[-1], self.env.dev[-1]] + list(self.elb_hi[:self.ne] if self.ne else []))
        wa = 0.03  # m of offset worth one unit of (1 - align)

        def resid(qq):
            C, n = self.fk(qq, R, hgt)
            j = int(np.argmin(np.sum((Pp - C) ** 2, axis=1)))
            v = Vp[j] / max(np.linalg.norm(Vp[j]), 1e-6)
            off = C - Pp[j]
            off = off - np.dot(off, v) * v  # perpendicular to the path
            # Palm catch: wrist flexion past WRIST_FREE costs like the grid pick (1 cm of
            # path offset = one unit there, so 0.01 x sqrt(neutral) per WRIST_SCALE here).
            wpen = 0.01 * math.sqrt(wn) * max(0.0, abs(qq[1]) - WRIST_FREE) / WRIST_SCALE
            return np.concatenate([off, [wa * (1 - float(np.dot(n, -v))), wpen]]), j, float(np.dot(n, -v))

        wn = self.par.get("neutral", 0.0)
        for _ in range(iters):
            r0, j, al = resid(q)
            nq = len(q)
            J = np.empty((5, nq))
            for a in range(nq):
                dq = np.zeros(nq); dq[a] = 0.01
                J[:, a] = (resid(q + dq)[0] - r0) / 0.01
            step = np.linalg.lstsq(J.T @ J + 1e-4 * np.eye(nq), -J.T @ r0, rcond=None)[0]
            q = np.clip(q + np.clip(step, -0.3, 0.3), lo, hi)
        r0, j, al = resid(q)
        return q, float(np.linalg.norm(r0[:3])), al, ts[j]

    def observation(self, t):
        """Policy input (12 values) at decision time."""
        x = self.ekf.x
        v = x[3:6]
        sp = np.linalg.norm(v)
        n = self.P_n[self.plan[0]]
        vh = v / max(sp, 1e-6)
        am = x[7:10]
        drag = x[6] * sp * sp
        return np.array([
            self.D_est / 0.1, sp / 9.0, float(np.dot(vh, -n)), vh[1], vh[2],
            (self.t_c - t) / 0.3, self.plan[1] / 0.02, drag / 50.0, np.linalg.norm(am) / 30.0,
            self.target[0], self.target[1], self.target[2],
        ], dtype=np.float32)

    # -- control -------------------------------------------------------------------------
    def control(self, t, contact_now):
        p = self.p
        par = self.par
        # Replan at 50 Hz until the freeze (last 60 ms: humans stop correcting).
        if self.ekf.x is not None and self.ekf.n >= 8 and not self.frozen and t - self.last_plan_t >= 0.02:
            self.replan(t)
            self.last_plan_t = t
            if not self.decided and self.plan is not None and self.ekf.n >= 10:
                self.obs = self.observation(t)
                act = self.policy(self.obs)
                self.par = par = dict(zip(PNAMES, act))
                self.decided = True
            if self.t_c is not None and self.t_c - t < FREEZE_S and self.ekf.n >= 12:
                self.frozen = True
        elif self.frozen and ROLL and self.fired is None and t - self.last_plan_t >= 0.01:
            # Rolling freeze (perception study, 2026-11-29): after the freeze the pose plan
            # stays (ROLL=1) or takes one bounded correction step (ROLL=2), and the contact
            # time t_c (closure timing, retreat) follows the newest estimate.
            self.last_plan_t = t
            pr = self.ekf.predict(t, horizon=0.3, dt=0.002)
            if pr is not None:
                ts_, Pp, Vp = pr
                R = self.D_est / 2 + self.par["depth_mm"] / 1000.0
                hgt = self.aim_z()
                if ROLL >= 2:
                    q, dm, al, tc = self.refine(self.target.copy(), Pp, Vp, ts_, R, hgt, iters=1)
                    self.target = self.target + np.clip(q - self.target, -ROLL_STEP, ROLL_STEP)
                C, _ = self.fk(self.target, R, hgt)
                j = int(np.argmin(np.sum((Pp - C) ** 2, axis=1)))
                if 0 < j < len(ts_) - 1:
                    self.t_c = float(ts_[j])
        x = np.zeros(NU); kp = np.zeros(NU); kd = np.zeros(NU); ff = np.zeros(NU)
        mref = p.act.reflected_mass
        # Wrist and pronation: impedance to the target pose, gravity feed-forward.
        tgt = self.target.copy()
        if self.t_c is not None and par["retreat"] > 0 and t > self.t_c - 0.015 and self.hold_from is None:
            # Move the cup with the ball over the retreat interval (velocity matching).
            f = min(1.0, (t - (self.t_c - 0.015)) * par["retreat"] / max(0.03, self.retreat_dt * 2.0))
            tgt = self.target + f * (self.retreat_target - self.target)
        if self.hold_from is not None:
            # Cradle: wrist extension rotates the palm up under the ball.
            f = min(1.0, (t - self.hold_from) / 0.35)
            tgt = self.hold_pose + f * np.array([0.0, -par["cradle_deg"] * DEG, 0.0] + [0.0] * self.ne)
            tgt[1] = max(tgt[1], -55 * DEG)
        # Smooth reach (SPEC 4T wrist 300 deg/s): the pose command moves toward the plan at
        # a bounded speed and acceleration, so a re-plan never jerks the hand (a jerk flings
        # the light fingers and spoils the preshape).
        if self.tgt_f is None:
            self.tgt_f = self.cur_q()
            self.tgt_v = np.zeros(self.nq)
            self.vmax = np.array([WRIST_VMAX] * 3 + (list(self.elb_vmax[:self.ne]) if self.ne else []))
            self.amax = np.array([WRIST_AMAX] * 3 + (list(self.elb_amax[:self.ne]) if self.ne else []))
        dt = CTRL_DT
        err = tgt - self.tgt_f
        v_des = np.clip(err / 0.04, -self.vmax, self.vmax)
        self.tgt_v += np.clip(v_des - self.tgt_v, -self.amax * dt, self.amax * dt)
        self.tgt_f = self.tgt_f + self.tgt_v * dt
        tgt = self.tgt_f
        kw = KP_WRIST
        if self.t_c is not None and (self.t_c - 0.010 <= t <= self.t_c + par["soft_ms"] / 1000.0 or contact_now and t <= self.give_until):
            kw = KP_WRIST * par["give"]
        if contact_now and self.give_until < 0:
            self.give_until = t + par["soft_ms"] / 1000.0
        if self.n_el:
            # Elbow: the joint motor tracks the filtered pose (planner off: held at 0), with
            # the same give as the wrist around contact.
            qe = np.zeros(self.n_el); ve = np.zeros(self.n_el)
            qe[:self.ne] = tgt[3:]; ve[:self.ne] = self.tgt_v[3:]
            p.elbow_ref = (qe, ve, kw / KP_WRIST)
        bias = p.d.qfrc_bias
        h = p.hand
        for j, uname, r, sgn in (("pro", "PRO", h.r_pro, 1.0), ("wrist_flex", "WFX", h.r_wrist, 1.0), ("wrist_dev", "WDV", h.r_wdv, 1.0)):
            ui = U[uname]
            qi = {"pro": 0, "wrist_flex": 1, "wrist_dev": 2}[j]
            x[ui] = r * tgt[qi]
            kp[ui] = kw
            kd[ui] = 2 * math.sqrt(kw * p.act.refl_u(ui))
            # Feed-forward: gravity and the torque the finger and thumb tendons put on this
            # joint (they cross the wrist): the wrist co-contracts as a human wrist does when
            # the hand grips, else a strong closure flexes the wrist and dumps the ball.
            lt = p.loop_ten[uname]
            own = r * (p.m.tendon_stiffness[lt] * p.d.ten_length[lt] + p.m.tendon_damping[lt] * p.d.ten_velocity[lt])
            other = p.d.qfrc_passive[p.vadr[j]] - own
            ff[ui] = (bias[p.vadr[j]] - other) / r
        # Fingers.
        D = self.D_est
        if self.decided and self.plan is not None:
            self.o_pre = par["opp"] * OPP_TONE
            # Finger preshape as an MCP angle held in joint space (the wrist moves the FDP path,
            # so a fixed spool position would curl the fingers as the wrist extends). The grip
            # aperture (thumb to fingers, SPEC 4T) is an outcome, logged against human data.
            # Finger preshape as an MCP angle (a hood the ball enters under); the grip
            # aperture (SPEC 4T, thumb to fingers) is the outcome, logged against human data.
            self.mcp_pre = par["mcp_deg"] * DEG
        closing = self.t_c is not None and t >= self.t_c - par["lead_ms"] / 1000.0
        if closing and self.fired is None:
            self.fired = t
        if self.fired is not None and self.hold_from is None and t >= self.fired + 0.13:
            self.hold_from = t
            self.hold_pose = self.cur_q()
        if not closing:
            # Fingers: spool position control (stable through the reflected rotor mass and
            # the series spring), with a slow outer loop on the MCP angle (the wrist moves the
            # FDP path) and a taut guard: a slack flexor gets taken up at 50 mm/s so no slack
            # is left when the closure fires (slack cost ~100 ms at the spool's no-load speed).
            target = self.mcp_pre if self.mcp_pre is not None else 0.0
            _, Tu = p.tensions()
            for k, f in enumerate(FINGERS):
                e = target - p.q(f"{f}_mcp")
                dx = 0.03 * e * CTRL_DT / 0.05
                if Tu[FDP[k]] < FDP_TAUT:
                    dx = max(dx, 0.05 * CTRL_DT)
                self.x_fdp[k] = float(np.clip(self.x_fdp[k] + dx, -0.02, 0.04))
            x[FDP] = self.x_fdp
            kp[FDP] = KP_POS
            kd[FDP] = 2 * math.sqrt(KP_POS * mref)
            # Thumb out of the ball's path: EPL holds it extended and radial (hitchhiker
            # posture), OPP and FPL keep a light tone.
            ff[U["OPP"]] = self.o_pre
            ff[U["FPL"]] = 0.5
            kd[U["OPP"]] = kd[U["FPL"]] = 20.0
            ff[U["EDC"]] = par["edc"]
            ff[U["EPL"]] = 4.0
            x[U["TAB"]] = p.hand.r_tab * par["tab_pre_deg"] * DEG
            kp[U["TAB"]] = KP_WRIST
            kd[U["TAB"]] = 2 * math.sqrt(KP_WRIST * p.act.reflected_mass)
        else:
            fpk = p.act.f_peak
            level = par["close"] if self.hold_from is None else par["hold"]
            # Force onset ramp (quadratic): flexion starts gently `lead` before contact, as
            # human finger flexion does, and reaches full force after `ramp`.
            rp = min(1.0, (t - self.fired) / max(par["ramp_ms"] / 1000.0, 1e-3)) ** 2 if self.hold_from is None else 1.0
            level *= rp
            # Speed-limited closure: each flexor tracks a reference pulled in at `vclose`
            # from where it was at the fire, through a stiff spring, and the force is capped
            # at the closure (then hold) level. Free fingers move at vclose; a finger that
            # meets the ball stops and the force builds to the cap (squeeze, no slam).
            ux = p.unit_x()
            uv = p.unit_v()
            if self.x_fire is None:
                self.x_fire = ux.copy()
            vc = par["vclose"]
            mref = p.act.reflected_mass
            kc = 20000.0
            bc = 2.0 * math.sqrt(kc * mref)
            for k, ui in enumerate(FDP):
                xr = self.x_fire[ui] + min(vc * (t - self.fired), 0.06)
                fk = kc * (xr - ux[ui]) + bc * (vc - uv[ui])
                ff[ui] = float(np.clip(fk, 0.0, level * fpk))
            # The thumb closes `thumb_lag` after the fingers start: it must not sweep across the
            # ball's path before the ball is in the palm.
            tl = t - self.fired - par["thumb_lag_ms"] / 1000.0
            rt = min(1.0, max(0.0, tl) / max(par["ramp_ms"] / 1000.0, 1e-3)) ** 2 if self.hold_from is None else 1.0
            th = rt * par["thumb"] * (1.0 if self.hold_from is None else par["hold"] / max(par["close"], 1e-3))
            ff[U["FPL"]] = max(th * fpk, 0.5)
            ff[U["OPP"]] = max(th * fpk * par["opp_frac"], self.o_pre)
            ff[U["EDC"]] = par["edc"] if self.hold_from is None else 2.0
            ff[U["EPL"]] = 4.0 if tl < 0 and self.hold_from is None else par["epl_close"]
            # TAB swings the thumb from its preshape abduction to the closing one with the
            # thumb ramp (it starts with the thumb, after thumb_lag).
            ab = par["tab_pre_deg"] + (rt if self.hold_from is None else 1.0) * (par["tab_close_deg"] - par["tab_pre_deg"])
            x[U["TAB"]] = p.hand.r_tab * ab * DEG
            kp[U["TAB"]] = KP_WRIST
            kd[U["TAB"]] = 2 * math.sqrt(KP_WRIST * p.act.reflected_mass)
            kd[FDP] = 0.0
            # Wrist budget: keep the flexors' wrist moment inside what WFX can resist.
            # Capacity = WFX peak force (its own 6 mm spool) x the CAD WFX radius, 1.87 N m on
            # 45c5fc18 as tendons.json wrist.wfx_capacity says; the flexors' moment uses their
            # live wrist moment arms from the tendon Jacobian (so a re-routing through the
            # wrist axis lifts the cap by itself).
            wb = par.get("wbudget", 6.0)
            if wb < 6.0:
                m_cap = wb * p.act.f_peak_u(U["WFX"]) * p.hand.r_wrist
                fl = FDP + [U["FPL"]]
                arms = p.wrist_flexor_arms(fl)
                m_flex = float(np.sum(arms * ff[fl]))
                if m_flex > m_cap:
                    ff[fl] = ff[fl] * (m_cap / m_flex)
        if len(self.ap_log) < 4000:
            self.ap_log.append((t, aperture(p)))
        return Cmd(x=x, kp=kp, kd=kd, ff=ff)
