"""The simulated hand as the firmware sees it: 11 muscle units (BLDC + stage + spool, FOC
current limit and back-EMF torque-speed curve), series elastic tendons, encoders, pad
contacts. Stepped at 1 kHz control (4 physics steps of 0.25 ms).

Unit commands are impedance targets at the spool, as an FOC position/impedance loop runs
them: F = ff + kp (x_target - x) - kd v, clamped to the motor's torque-speed envelope.
"""
from __future__ import annotations

import math
from dataclasses import dataclass

import mujoco
import numpy as np

from .model import build_xml
from .params import DEG, FINGERS, UNITS, Hand, load_actuator

CTRL_DT = 0.001
NU = len(UNITS)
U = {u: i for i, u in enumerate(UNITS)}

# Spatial tendons per unit (EDC has four).
UNIT_TENDONS = {
    "FDP2": ["t_FDP2"], "FDP3": ["t_FDP3"], "FDP4": ["t_FDP4"], "FDP5": ["t_FDP5"],
    "EDC": [f"t_EDC_{f}" for f in FINGERS], "FPL": ["t_FPL"], "EPL": ["t_EPL"], "OPP": ["t_OPP"],
    "WFX": ["t_WFX"], "WDV": ["t_WDV"], "PRO": ["t_PRO"], "TAB": ["t_TAB"],
}
HAND_GEOM_PREFIX = ("pad_", "palm_", "index_", "middle_", "ring_", "little_", "thumb_", "forearm", "elbow")


@dataclass
class Cmd:
    """Impedance command per unit (arrays of NU)."""
    x: np.ndarray
    kp: np.ndarray
    kd: np.ndarray
    ff: np.ndarray


class Plant:
    def __init__(self, hand: Hand | None = None, xml: str | None = None):
        self.hand = hand or Hand()
        if xml is None:
            xml, self.builder = build_xml(self.hand)
        self.xml = xml
        self.m = mujoco.MjModel.from_xml_string(xml)
        self.d = mujoco.MjData(self.m)
        self.act = load_actuator()
        m = self.m
        self.nsub = int(round(CTRL_DT / m.opt.timestep))
        self.jid = {m.joint(i).name: i for i in range(m.njnt)}
        self.qadr = {n: m.jnt_qposadr[i] for n, i in self.jid.items()}
        self.vadr = {n: m.jnt_dofadr[i] for n, i in self.jid.items()}
        self.slide_q = np.array([self.qadr[f"s_{u}"] for u in UNITS])
        self.slide_v = np.array([self.vadr[f"s_{u}"] for u in UNITS])
        self.ten = {m.tendon(i).name: i for i in range(m.ntendon)}
        # Main tendon first (k_series reads it), then the coil-bind stop where the model has one.
        self.unit_ten = [[self.ten[t] for t in UNIT_TENDONS[u]] + ([self.ten[f"t_{u}_cb"]] if f"t_{u}_cb" in self.ten else []) for u in UNITS]
        self.cb_ten = {self.ten[n] for n in self.ten if n.endswith("_cb")}
        self.ball_body = m.body("ball").id
        self.ball_geom = m.geom("ball").id
        self.ball_q = self.qadr["ball"]
        self.ball_v = self.vadr["ball"]
        self.loop_ten = {u: mujoco.mj_name2id(m, mujoco.mjtObj.mjOBJ_TENDON, f"t_{u}") for u in ("WFX", "WDV", "PRO", "TAB")}
        self.hand_geoms = np.array([g for g in range(m.ngeom) if m.geom(g).name.startswith(HAND_GEOM_PREFIX) and m.geom_contype[g] != 0])
        self.is_hand_geom = np.zeros(m.ngeom, bool)
        self.is_hand_geom[self.hand_geoms] = True
        self.pad_geoms = np.array([g for g in self.hand_geoms if m.geom_priority[g] >= 1 and "shell" not in m.geom(g).name and not m.geom(g).name.startswith(("forearm", "elbow"))
                                   and (self.builder.geom_info.get(m.geom(g).name, ("tpu",))[0].startswith("tpu") if hasattr(self, "builder") else True)])
        self.floor_geom = m.geom("floor").id
        # Per-geom pad thickness (compression allowance = thickness x strain).
        h = self.hand
        self.allow = np.zeros(m.ngeom)
        self.geom_info = getattr(getattr(self, "builder", None), "geom_info", {}) or {}
        # Per-geom contact class for contact.py: (material, segment) with segment "palm" (the
        # palm and forearm behind the contact) or "finger" (one phalanx chain).
        self.geom_mat = {}
        for g in self.hand_geoms:
            n = m.geom(g).name
            gi = self.geom_info.get(n)
            if gi is not None:
                mat, part = gi
                seg = "palm" if part in ("palm", "palm_pad", "carpus", "forearm_sleeve", "wrist_skin", "elbow_cap") else "finger"
                self.geom_mat[g] = (mat, seg)
                if mat == "tpu_palm":
                    self.allow[g] = h.pad_t_palm * h.pad_strain_max
                elif mat == "tpu":
                    self.allow[g] = (h.pad_t_thenar if part == "thenar_pad" else h.pad_t_tip) * h.pad_strain_max
                else:
                    self.allow[g] = h.rigid_allow
                continue
            if n.startswith("pad_"):
                self.allow[g] = h.pad_t_palm * h.pad_strain_max
            elif n.startswith(("forearm", "elbow", "palm_shell")):
                self.allow[g] = 0.0005  # rigid shell: half a millimetre of numerical overlap
            else:
                self.allow[g] = h.pad_t_finger * h.pad_strain_max
        self.k_series = np.array([m.tendon_stiffness[ts[0]] for ts in self.unit_ten])
        self.dist_tips = [m.site(f"{f}_tip").id for f in FINGERS] + [m.site("thumb_tip").id]
        self.cup_site = m.site("cup").id
        self.palm_body = m.body("palm").id
        self.strength = np.ones(NU)
        self.rest_len = None
        self.reset()

    # -- state ---------------------------------------------------------------------------
    def reset(self, qpose: dict | None = None):
        m, d = self.m, self.d
        mujoco.mj_resetData(m, d)
        if qpose:
            for n, val in qpose.items():
                d.qpos[self.qadr[n]] = val
        mujoco.mj_forward(m, d)
        if self.rest_len is None:
            # Rest lengths of the spatial tendons at the home pose with the sliders at zero.
            self.rest_len = d.ten_length.copy()
        self.set_slack()
        self.t = 0.0

    def set_slack(self, flexor_slack=0.0005, extensor_slack=0.0):
        m = self.m
        for u, ts in zip(UNITS, self.unit_ten):
            for t in ts:
                if m.tendon_lengthspring[t][1] == 0 and m.tendon_lengthspring[t][0] == 0:
                    continue  # fixed loops: bilateral spring at 0
                s = extensor_slack if u in ("EDC", "EPL") else flexor_slack
                if t in self.cb_ten:
                    s += self.hand.se_x_solid()  # coil bind: slack until the spring is solid
                m.tendon_lengthspring[t] = [0.0, self.rest_len[t] + s]

    def scale_stiffness(self, k_scale: float):
        m = self.m
        if not hasattr(self, "_k0"):
            self._k0 = m.tendon_stiffness.copy()
        m.tendon_stiffness[:] = self._k0 * k_scale

    def unit_x(self):
        return self.d.qpos[self.slide_q].copy()

    def unit_v(self):
        return self.d.qvel[self.slide_v].copy()

    def tensions(self):
        """Tension per spatial tendon (N), from the spring dead band, and per unit (sum)."""
        m, d = self.m, self.d
        L = d.ten_length
        T = np.zeros(m.ntendon)
        for t in range(m.ntendon):
            lo, hi = m.tendon_lengthspring[t]
            k = m.tendon_stiffness[t]
            if hi == 0 and lo == 0:
                T[t] = k * L[t]
            elif L[t] > hi:
                T[t] = k * (L[t] - hi)
        per_unit = np.array([T[ts].sum() for ts in self.unit_ten])
        return T, per_unit

    # -- motor model ---------------------------------------------------------------------
    def motor_force(self, F_cmd: np.ndarray, v: np.ndarray):
        """Clamp the commanded spool force to the motor envelope at the present speed. Returns
        the force and the motor current (A) estimate (tau / Kt, Kt from the no-load speed)."""
        a = self.act
        out = np.empty(NU)
        cur = np.empty(NU)
        kt = 12.0 / a.w0  # V s/rad = N m/A, ideal motor
        for i in range(NU):
            w = v[i] / a.spool_r * a.ratio
            tau_lim = a.motor_torque_limit(w) * self.strength[i]
            f_lim = tau_lim * a.ratio * a.efficiency / a.spool_r
            # Driving against the motion (braking) is limited by the current limit only.
            if F_cmd[i] * v[i] < 0:
                f_lim = a.tau_peak * self.strength[i] * a.ratio / a.efficiency / a.spool_r
            out[i] = float(np.clip(F_cmd[i], -f_lim, f_lim))
            cur[i] = abs(out[i] * a.spool_r / a.ratio) / kt
        return out, cur

    def step(self, cmd: Cmd, ext=None):
        """One 1 ms control tick. ext(plant) is called before every physics substep (ball
        aerodynamics)."""
        m, d = self.m, self.d
        x = self.unit_x()
        v = self.unit_v()
        F = cmd.ff + cmd.kp * (cmd.x - x) - cmd.kd * v
        F, cur = self.motor_force(F, v)
        self.last_force = F
        self.last_current = cur
        d.ctrl[:] = F
        self.abd_springs()
        for _ in range(self.nsub):
            if ext is not None:
                ext(self)
            mujoco.mj_step(m, d)
        self.t += CTRL_DT

    def abd_springs(self):
        """Passive abduction: the TPU collateral ligaments pull each finger toward its rest
        spread, which converges as the MCP flexes (human fingers converge in flexion)."""
        m, d, h = self.m, self.d, self.hand
        for f in FINGERS:
            j = self.jid[f"{f}_abd"]
            mcp = d.qpos[self.qadr[f"{f}_mcp"]]
            rest = h.abd_rest_deg[f] * DEG
            ref = rest * max(0.0, 1.0 - mcp / (70 * DEG))
            m.qpos_spring[self.qadr[f"{f}_abd"]] = ref

    # -- queries -------------------------------------------------------------------------
    def q(self, name):
        return self.d.qpos[self.qadr[name]]

    def ball_contacts(self):
        """Ball-hand contacts: list of (geom, dist, force normal N, pos)."""
        m, d = self.m, self.d
        out = []
        f6 = np.zeros(6)
        for i in range(d.ncon):
            c = d.contact[i]
            g1, g2 = c.geom1, c.geom2
            if g1 == self.ball_geom and self.is_hand_geom[g2]:
                g = g2
            elif g2 == self.ball_geom and self.is_hand_geom[g1]:
                g = g1
            else:
                continue
            mujoco.mj_contactForce(m, d, i, f6)
            out.append((g, c.dist, f6[0], c.pos.copy()))
        return out

    def ball_on_floor(self):
        d = self.d
        for i in range(d.ncon):
            c = d.contact[i]
            if (c.geom1 == self.ball_geom and c.geom2 == self.floor_geom) or (c.geom2 == self.ball_geom and c.geom1 == self.floor_geom):
                return True
        return False
