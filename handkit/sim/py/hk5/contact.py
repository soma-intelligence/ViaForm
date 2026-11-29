"""Ball-pad contact: TPU pad law, ball restitution, friction, set per episode.

Pad law (thin bonded layer, sphere radius R, effective modulus E, thickness t): small
indentation F = pi E R d^2 / t. MuJoCo contacts are mass-normalised constraints, so each hand
geom gets a direct stiffness k = K / m_eff (1/s^2) where K is the secant of the pad law at
the allowed compression d_a = strain_max t (K = pi E R d_a / t = pi E R strain_max), m_eff
the reduced mass of the ball against that segment, and a damping that gives the episode's
restitution: e = e_ball x pad factor (TPU 95A rebound resilience about 50 %).
Calibrated on a fixed pad (calibrate.py): restitution within 0.03 of the target for 57 g and
150 g balls at 3 to 9 m/s, see docs/handkit/sim/r5/calibration.json.
"""
from __future__ import annotations

import math

import numpy as np

# Effective mass of the hand behind each contact class (kg): palm and forearm (hand on the
# wrist loop, about 0.3 kg), a phalanx (its chain, about 0.03 kg).
M_SEG_PALM = 0.30
M_SEG_FINGER = 0.03


# Restitution of a UNILATERAL linear spring-damper contact (the pad only pushes: the ball
# leaves when k x + c v reaches 0, before the spring is back at rest), against the damping
# ratio. The bilateral formula zeta = -ln e / sqrt(pi^2 + ln^2 e) under-damps it: e = 0.15
# came out 0.24 in MuJoCo (cross-check 2026-11-27, docs/handkit/sim/r5/crosscheck.json).
# Table from integrating x'' + 2 zeta x' + x = 0 from x = 0, v = 1 until the force is 0.
_ZETA = [0.0, 0.02, 0.04, 0.06, 0.08, 0.1, 0.12, 0.14, 0.16, 0.18, 0.2, 0.22, 0.24, 0.26, 0.28, 0.3, 0.32, 0.34, 0.36, 0.38, 0.4, 0.42, 0.44, 0.46, 0.48, 0.5, 0.52, 0.54, 0.56, 0.58, 0.6, 0.62, 0.64, 0.66, 0.68, 0.7, 0.72, 0.74, 0.76, 0.78, 0.8, 0.82, 0.84, 0.86, 0.88, 0.9, 0.92, 0.94, 0.96, 0.98, 1.0, 1.02, 1.04, 1.06, 1.08, 1.1, 1.12, 1.14, 1.16, 1.18, 1.2, 1.22, 1.24, 1.26, 1.28, 1.3, 1.32, 1.34, 1.36, 1.38, 1.4, 1.42, 1.44, 1.46, 1.48, 1.5]
_E_UNI = [1.0, 0.93984, 0.88465, 0.83392, 0.78719, 0.74408, 0.70422, 0.66732, 0.6331, 0.60131, 0.57174, 0.54419, 0.51848, 0.49447, 0.47201, 0.45097, 0.43125, 0.41273, 0.39532, 0.37895, 0.36352, 0.34898, 0.33526, 0.32229, 0.31003, 0.29843, 0.28744, 0.27702, 0.26714, 0.25776, 0.24884, 0.24035, 0.23228, 0.22459, 0.21727, 0.21028, 0.20361, 0.19724, 0.19116, 0.18534, 0.17978, 0.17445, 0.16935, 0.16446, 0.15977, 0.15528, 0.15096, 0.14682, 0.14284, 0.13901, 0.13533, 0.13179, 0.12838, 0.1251, 0.12194, 0.11889, 0.11596, 0.11313, 0.11039, 0.10775, 0.10521, 0.10275, 0.10037, 0.09807, 0.09585, 0.0937, 0.09161, 0.0896, 0.08765, 0.08576, 0.08393, 0.08216, 0.08044, 0.07877, 0.07715, 0.07558]


def zeta_for(e):
    """Damping ratio giving restitution e on a unilateral contact (table above)."""
    e = min(max(e, _E_UNI[-1]), 0.999)
    for i in range(len(_ZETA) - 1):
        e0, e1 = _E_UNI[i], _E_UNI[i + 1]
        if e1 <= e <= e0:
            return _ZETA[i] + (_ZETA[i + 1] - _ZETA[i]) * (e0 - e) / max(e0 - e1, 1e-12)
    return _ZETA[-1]


def zeta_bilateral(e):
    e = min(max(e, 0.02), 0.98)
    le = math.log(e)
    return -le / math.sqrt(math.pi ** 2 + le ** 2)


def configure(plant, R, mass, e_ball, mu, inertia_k=0.4):
    m = plant.m
    h = plant.hand
    bg = plant.ball_geom
    bb = plant.ball_body
    m.geom_size[bg][0] = R
    m.geom_rbound[bg] = R
    m.body_mass[bb] = mass
    m.body_inertia[bb] = [inertia_k * mass * R * R] * 3
    # Friction: the hand geoms carry priority 1, so MuJoCo uses THEIR friction, solref and
    # solimp for every ball contact (not the max of the pair). The episode's ball-pad
    # coefficient is therefore written on every hand geom (a 0 here made every grasp
    # frictionless: the bug found 2026-11-27, see README).
    fr = [mu, 0.004 * R / 0.033, 0.0002]
    m.geom_friction[bg] = fr
    e_palm = e_ball * h.pad_e_palm
    e_fing = e_ball * h.pad_e_finger
    e = e_palm
    # Stability cap of the direct stiffness: omega dt <= 0.5.
    k_cap = (0.5 / m.opt.timestep) ** 2
    K = math.pi * h.pad_E * R * h.pad_strain_max
    gm = getattr(plant, "geom_mat", {})
    for g in plant.hand_geoms:
        name = m.geom(g).name
        if g in gm:
            # CAD mesh pieces: material from the part (meshes.PARTS, params.Hand).
            mat, sg = gm[g]
            seg = M_SEG_PALM if sg == "palm" else M_SEG_FINGER
            meff = mass * seg / (mass + seg)
            if mat == "tpu_palm":
                k = min(math.pi * h.palm_E * R * h.pad_strain_max / meff, k_cap)
                e_g = e_palm
            elif mat == "tpu":
                k = min(math.pi * h.tip_E * R * h.pad_strain_max / meff, k_cap)
                e_g = e_fing
            else:
                k = k_cap
                e_g = e_ball * h.pad_e_shell
            b = 2 * zeta_for(e_g) * math.sqrt(k)
            allow = max(plant.allow[g], 0.0005)
            if mat.startswith("tpu") and h.pad_stiffen > 1.0:
                # End-of-travel stiffening of the printed TPU pad (densification of the
                # gyroid, then the PETG core behind it). In MuJoCo the constraint follows
                # its reference spring k by the impedance d, so the dynamic stiffness is
                # about d k: d rises from dmin to dmax over `pad_dens_strain` x the pad
                # thickness (t = 2 x allow), with k and b scaled up by s = dmax / dmin so
                # the small-strain law (0.9 k, the calibrated pad) is unchanged. s is
                # capped by the stability limit k_cap.
                t_pad = allow / max(h.pad_strain_max, 1e-6)
                sc = min(h.pad_stiffen, k_cap / k)
                dmin = 0.9 / sc
                m.geom_solref[g] = [-k * sc, -b * sc ** h.pad_stiffen_bexp]
                m.geom_solimp[g] = [dmin, 0.99, h.pad_dens_strain * t_pad, h.pad_dens_mid, h.pad_dens_power]
            else:
                m.geom_solref[g] = [-k, -b]
                m.geom_solimp[g] = [0.9, 0.9999, allow, 0.5, 2]
            m.geom_friction[g] = fr if mat != "petg" else [min(mu, h.mu_shell * 1.5), fr[1], fr[2]]
            continue
        seg = M_SEG_PALM if name.startswith(("pad_", "palm_", "forearm", "elbow")) else M_SEG_FINGER
        meff = mass * seg / (mass + seg)
        Kg = math.pi * h.palm_E * R * h.pad_strain_max if name.startswith("pad_") else K
        k = min(Kg / meff, k_cap)
        if name.startswith(("palm_shell", "forearm", "elbow")):
            k = k_cap  # rigid PETG shell
        z = zeta_for(e_palm if seg == M_SEG_PALM else e_fing)
        b = 2 * z * math.sqrt(k)
        m.geom_solref[g] = [-k, -b]
        # Impedance rises over the allowed compression (densification of the printed pad).
        allow = max(plant.allow[g], 0.0005)
        m.geom_solimp[g] = [0.9, 0.9999, allow, 0.5, 2]
        m.geom_friction[g] = fr
    # Mass and inertia changed: recompute MuJoCo's derived constants (else the mass matrix
    # keeps the compiled ball mass while gravity uses the new one).
    import mujoco
    mujoco.mj_setConst(m, plant.d)
    mujoco.mj_resetData(m, plant.d)
    return {"e_contact": e, "e_finger": e_fing, "K_pad_N_per_m": K}


def set_timestep(plant, mass):
    """Light balls need a shorter step for the same pad stiffness (omega dt <= 0.5)."""
    # The pad law K / m sets omega = sqrt(K / m): 2 g on a 35 mm ball is 10,500 rad/s. The
    # step keeps omega dt <= 0.5 up to the cap below; lighter balls than about 6 g still get
    # a capped (softer) pad, logged as such (cross-check: penetration up to 6x the true pad
    # for 2 g balls at 0.125 ms, halved at 0.0625 ms).
    dt = 0.0000625 if mass < 0.006 else (0.000125 if mass < 0.02 else 0.00025)
    plant.m.opt.timestep = dt
    plant.nsub = int(round(0.001 / dt))
    return dt
