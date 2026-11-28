"""R5 parameters: SPEC section 2 (size), 3 (ranges), 4T (R5 muscles, actuators, catch).

Every number used by the model lives here with its source. CAD numbers are read from
docs/handkit/cad (assembly.json and, when the CAD workstream writes them, the R5 tendon
routing) by cad.py; this file holds the parametric fallback and the actuator placeholders.
"""
from __future__ import annotations

import json
import math
import os
from dataclasses import dataclass, field, asdict

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", "..", ".."))
DOCS = os.path.join(ROOT, "docs", "handkit", "sim")
CAD_DOCS = os.path.join(ROOT, "docs", "handkit", "cad")
ACTUATOR_JSON = os.path.join(ROOT, "handkit", "actuator.json")
RUNS = os.path.join(ROOT, "handkit", "sim", "runs")

DEG = math.pi / 180.0


@dataclass
class Actuator:
    """One muscle unit: BLDC + reduction stage + tendon spool (SPEC 4T placeholders)."""
    source: str = "SPEC 4T placeholder (handkit/actuator.json absent)"
    motor_mass_kg: float = 0.032
    tau_cont: float = 0.06        # N m continuous
    tau_peak: float = 0.12        # N m peak (FOC current limit)
    no_load_rpm: float = 2800.0   # at 12 V
    # Stall torque at 12 V if the current were not limited. Placeholder: 2 x peak, so the FOC
    # current limit is the active bound up to half the no-load speed (assumption, replaced by
    # the actuator.json torque-speed curve when it exists).
    tau_stall_v: float = 0.24
    ratio: float = 6.0
    efficiency: float = 0.85       # printed cycloidal/planetary stage, assumption
    spool_r: float = 0.005         # m
    # Rotor inertia, 2204 to 2806 gimbal class outrunner: about 1.5e-6 kg m2 (assumption from
    # the rotor mass about 12 g at 12 mm radius ring: 12e-3 * 0.012^2 = 1.7e-6).
    rotor_inertia: float = 1.5e-6
    gear_friction_n: float = 1.5   # Coulomb friction at the tendon, N (assumption)
    curve: list | None = None      # [(rpm, N m), ...] from actuator.json when present

    @property
    def w0(self) -> float:
        return self.no_load_rpm * 2 * math.pi / 60.0

    @property
    def reflected_mass(self) -> float:
        """Rotor inertia seen at the tendon, kg."""
        return self.rotor_inertia * self.ratio ** 2 / self.spool_r ** 2

    @property
    def f_peak(self) -> float:
        return self.tau_peak * self.ratio * self.efficiency / self.spool_r

    @property
    def v_max(self) -> float:
        return self.w0 / self.ratio * self.spool_r

    def motor_torque_limit(self, w_motor: float) -> float:
        """Largest motor torque magnitude available at motor speed w (rad/s), same sign as
        the requested torque assumed to drive with the motion (worst case)."""
        if self.curve:
            rpm = abs(w_motor) * 60 / (2 * math.pi)
            pts = self.curve
            for (r0, t0), (r1, t1) in zip(pts, pts[1:]):
                if r0 <= rpm <= r1:
                    return t0 + (t1 - t0) * (rpm - r0) / max(r1 - r0, 1e-9)
            return pts[-1][1] if rpm > pts[-1][0] else pts[0][1]
        back = self.tau_stall_v * max(0.0, 1.0 - abs(w_motor) / self.w0)
        return min(self.tau_peak, back)


def load_actuator() -> Actuator:
    a = Actuator()
    if os.path.exists(ACTUATOR_JSON):
        try:
            j = json.load(open(ACTUATOR_JSON))
            m = j.get("motor", j)
            def g(*keys, default=None):
                for k in keys:
                    for d in (j, m, j.get("stage", {}), j.get("spool", {})):
                        if isinstance(d, dict) and k in d and isinstance(d[k], (int, float)):
                            return float(d[k])
                return default
            a.tau_cont = g("continuous_torque_nm", "tau_cont_nm", default=a.tau_cont)
            a.tau_peak = g("peak_torque_nm", "tau_peak_nm", default=a.tau_peak)
            a.no_load_rpm = g("no_load_rpm", "no_load_speed_rpm", default=a.no_load_rpm)
            a.ratio = g("ratio", "stage_ratio", "gear_ratio", default=a.ratio)
            r = g("spool_radius_mm", default=None)
            if r:
                a.spool_r = r / 1000.0
            a.motor_mass_kg = g("mass_g", "motor_mass_g", default=a.motor_mass_kg * 1000) / 1000.0
            ri = g("rotor_inertia_kg_m2", default=None)
            if ri:
                a.rotor_inertia = ri
            ts = g("stall_torque_nm", default=None)
            if ts:
                a.tau_stall_v = ts
            # Schema handkit-actuator/1 (electronics workstream, 2026-11-27): stage, spool,
            # motor blocks and a fingers peak curve of dicts (motor_rpm, tendon_force_n).
            st = j.get("stage", {}) if isinstance(j.get("stage"), dict) else {}
            sp = j.get("spool", {}) if isinstance(j.get("spool"), dict) else {}
            if isinstance(st.get("ratio"), (int, float)):
                a.ratio = float(st["ratio"])
            if isinstance(st.get("efficiency_model"), (int, float)):
                a.efficiency = float(st["efficiency_model"])
            if isinstance(sp.get("radius_mm_fingers_thumb"), (int, float)):
                a.spool_r = float(sp["radius_mm_fingers_thumb"]) / 1000.0
            if isinstance(m.get("rotor_inertia_kg_m2_estimate"), (int, float)):
                a.rotor_inertia = float(m["rotor_inertia_kg_m2_estimate"])
            if isinstance(m.get("mass_g_with_wire"), (int, float)):
                a.motor_mass_kg = float(m["mass_g_with_wire"]) / 1000.0
            dc = j.get("torque_speed_curve_fingers_peak")
            if isinstance(dc, list) and dc and isinstance(dc[0], dict):
                k = a.spool_r / (a.ratio * a.efficiency)  # tendon N to motor N m
                a.curve = sorted([(float(p["motor_rpm"]), float(p["tendon_force_n"]) * k) for p in dc])
                a.tau_peak = max(t for _, t in a.curve)
                a.no_load_rpm = max(r for r, _ in a.curve)
                a.tau_stall_v = a.tau_peak
                cc = j.get("torque_speed_curve_fingers_continuous")
                if isinstance(cc, list) and cc and isinstance(cc[0], dict):
                    a.tau_cont = max(float(p["tendon_force_n"]) * k for p in cc)
            curve = j.get("torque_speed_curve") or j.get("torque_speed")
            if isinstance(curve, list) and curve and isinstance(curve[0], (list, tuple)):
                a.curve = sorted([(float(p[0]), float(p[1])) for p in curve])
            a.source = "handkit/actuator.json"
        except Exception as e:  # keep the placeholder, say why
            a.source = f"SPEC 4T placeholder (actuator.json unreadable: {e})"
    return a


# Muscle units (SPEC 4T table). Order is the actuator order everywhere (model, fw bridge,
# episodes).
# TAB (unit 12, thumb CMC abduction, owner decision 2026-11-27) is last so the indices of the
# first eleven units stay as they were.
UNITS = ["FDP2", "FDP3", "FDP4", "FDP5", "EDC", "FPL", "EPL", "OPP", "WFX", "WDV", "PRO", "TAB"]
FINGERS = ["index", "middle", "ring", "little"]


@dataclass
class Hand:
    # Series elastic in every flexor (SPEC 4T): the CAD spring (handkit/cad model.rs
    # SEA_K_N_PER_MM, 1.1 mm music wire, 7.8 OD): 5.7 N/mm in series with the line, 5.3 N/mm
    # for the chain, coil bound at 68 N, then the line alone (80 N/mm). Same law as fw-core
    # r5::muscle::SeriesSpring::FLEXOR. The sim omits the 5 N preload (the chain stretch is
    # 0.9 mm long above 5 N) and puts the bind where the linear chain reaches 68 N, so the
    # force at the bind is right. Was 8 N/mm, linear (assumption) before 2026-11-27.
    k_se_flexor: float = 5700.0
    se_f_solid: float = 68.0
    se_coil_bind: bool = os.environ.get("HK5_COIL_BIND", "1") != "0"
    # Extensor hood slack take-up springs (per finger, EDC whiffletree), 2 N/mm.
    k_se_extensor: float = 2000.0
    # Dyneema 0.5 mm, about 0.3 m long: EA ~ 25 kN -> 80 kN/m; in series with the TPU spring.
    k_cable: float = 80000.0

    def se_x_solid(self):
        """Chain stretch (m) where the flexor spring goes solid."""
        return self.se_f_solid * (1.0 / self.k_se_flexor + 1.0 / self.k_cable)
    # Wrist and pronation drives: closed cable loops, stiffness at the joint (N m/rad), both
    # strands of the loop in parallel (2 x 80 kN/m on a 12 mm moment arm: 23 N m/rad), no
    # TPU coupling. The give at impact is impedance control (controller), not a spring: a
    # 6 N m/rad coupling let the wrist ring by 8 deg and the ball land 36 mm off the cup.
    k_wrist_rad: float = 23.0
    k_pro_rad: float = 23.0
    # Moment arms (m): FDP at MCP/PIP/DIP (human-like ratios, An et al. 1983 index FDP
    # about 11/8/5 mm, scaled to the R5 pulleys), EDC at MCP and PIP.
    r_fdp: tuple = (0.009, 0.007, 0.005)
    r_edc: tuple = (0.007, 0.005)
    r_wrist: float = 0.012
    r_pro: float = 0.012
    # TAB: closed loop round the 7 mm trapezium drum (CAD layout TAB_DRUM_R), both strands
    # in parallel: 2 x 80 kN/m x 0.007^2 = 7.8 N m/rad at the abduction pin.
    r_tab: float = 0.007
    k_tab_rad: float = 7.8
    # DIP coupled to PIP through the oblique retinacular link (SPEC 4T): DIP = 0.7 PIP.
    dip_ratio: float = 0.7
    # Passive abduction ligaments: TPU collateral, centre the finger, N m/rad.
    k_abd: float = 0.08
    abd_rest_deg: dict = field(default_factory=lambda: {"index": 4.0, "middle": 0.0, "ring": 4.0, "little": 8.0})
    # Passive joint stiffness (TPU ligaments, skin), N m/rad, and damping N m s/rad.
    k_joint: float = 0.02
    # PIP extension spring (TPU, preloaded): keeps the PIP straight while the spool runs at
    # speed (the free-closing tendon force is only a few N), so the finger closes MCP first and
    # wraps the ball; once the MCP stops on the ball the tendon force rises and the PIP flexes.
    # Without it the finger curls distal-first into a claw above the ball (sim, 2026-11-27).
    # R5 sim hypothesis, sent to CAD (cad_requests.md).
    k_pip: float = float(__import__('os').environ.get('HK5_KPIP', '0.12'))
    pip_preload_deg: float = float(__import__('os').environ.get('HK5_PIPPRE', '45'))
    b_joint: float = 0.002
    # R5 CAD thumb: CMC flexion return spring toward reposition (the OPP loop's reposition
    # strand is modelled as this spring), N m/rad.
    k_thumb_rep: float = 0.08
    # Pads (TPU 95A, printed, gyroid). Thickness m and the compression allowed (50 % strain).
    pad_t_finger: float = 0.004
    pad_t_palm: float = float(__import__('os').environ.get('HK5_PAD_T_PALM', '0.006'))
    # Extra palmar height of the thenar and hypothenar eminences (heel bowl), R5 hypothesis
    # tested by the sim (0 = pass-14 pads). See docs/handkit/sim/cad_requests.md.
    heel_proud: float = float(__import__('os').environ.get('HK5_HEEL', '0'))
    # Cupped palm what-if (CAD request 1): eminences and ridges proud of the palm centre, m.
    palm_cup: float = float(__import__('os').environ.get('HK5_CUP', '0'))
    pad_strain_max: float = 0.5
    # Effective modulus of the printed TPU 95A pad (solid 26 MPa, Ultimaker TPU 95A TDS;
    # printed gyroid about 15 %): 4 MPa (assumption, a press test on a printed coupon fixes it).
    pad_E: float = 4.0e6
    # Palm pad modulus (cad_requests item 7 what-if: a soft foam palm, HK5_PALM_E); default
    # the same printed TPU as the fingers.
    palm_E: float = float(__import__('os').environ.get('HK5_PALM_E', '4.0e6'))
    # TPU 95A rebound resilience about 50 % (energy) -> pad velocity factor sqrt(0.5) = 0.71.
    # That does not "kill the ball's rebound" (SPEC 4T). R5 sim hypothesis, sent to CAD as a
    # material requirement: the palm pads are a lossy layer (viscoelastic PU or TPU foam,
    # rebound resilience about 12 % -> factor 0.35, like the human palm's soft tissue); the
    # finger skins stay thin TPU 85A (resilience about 30 % -> 0.55). Overridable for the
    # sensitivity runs (HK5_PAD_PALM, HK5_PAD_FINGER).
    pad_restitution_factor: float = 0.71
    pad_e_palm: float = float(__import__('os').environ.get('HK5_PAD_PALM', '0.35'))
    pad_e_finger: float = float(__import__('os').environ.get('HK5_PAD_FINGER', '0.55'))
    # CAD meshes (meshes.py, 2026-11-27): the material of every piece comes from the CAD part.
    # TPU 85A finger, thumb and thenar pads at 20 % gyroid: E* = E_s rho^1.5 with E_s about
    # 12 MPa secant (85A) gives 1.1 MPa; measured pad thickness over the PETG phalanx 4.3 mm
    # (index tip) to 5 mm (little), thenar 4.5 mm. PETG shells (phalanges, palm core, carpus,
    # forearm): rigid, the ball's own restitution (factor 1.0) and its own deformation as the
    # allowance (HK5_RIGID_ALLOW, 2 mm: a hard ball flattens about that much at 9 m/s).
    tip_E: float = float(__import__('os').environ.get('HK5_TIP_E', '1.1e6'))
    pad_t_tip: float = 0.0043
    pad_t_thenar: float = 0.0045
    pad_e_shell: float = float(__import__('os').environ.get('HK5_PAD_SHELL', '1.0'))
    rigid_allow: float = float(__import__('os').environ.get('HK5_RIGID_ALLOW', '0.002'))
    mu_pad: float = 1.1
    mu_shell: float = 0.45
    # Forearm: SPEC 4T, elbow to wrist crease 265 mm, 95 x 75 belly, 60 x 40 wrist.
    forearm_len: float = 0.265
    pro_range_deg: tuple = (-80.0, 80.0)
    # Wrist ranges SPEC 3.
    wrist_flex_deg: tuple = (-60.0, 70.0)
    wrist_dev_deg: tuple = (-20.0, 30.0)
    # Elbow (world): fixed, forearm vertical, palm facing the thrower (+X world).
    elbow_height: float = 0.90


def spec_dict():
    a = load_actuator()
    h = Hand()
    d = {"actuator": asdict(a), "hand": asdict(h), "units": UNITS}
    d["actuator"]["derived"] = {"f_peak_n": a.f_peak, "v_max_m_s": a.v_max, "reflected_mass_kg": a.reflected_mass}
    return d
