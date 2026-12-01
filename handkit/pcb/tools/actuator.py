#!/usr/bin/env python3
"""HandKit R5 muscle unit: sizing, checks and handkit/actuator.json.

Run from the ViaForm root:  python3 handkit/pcb/tools/actuator.py
Writes handkit/actuator.json and prints the checks used by
docs/handkit/bom/actuator-choice.md. Standard library only.

Model (all SI):
  * FOC, amplitude-invariant dq frame: torque = Kt * iq, Kt = 8.27 / KV [N m/A];
    phase voltage amplitude limit Vbus / sqrt(3) * 0.95 (SVPWM, 5 % dead time
    and drop margin); back EMF amplitude = (2/3) Kt w; phase resistance R/2 of
    the vendor's line-to-line (interphase) value. Inductance is ignored (the
    electrical time constant is about 0.1 ms, against 25 ms moves).
  * Tendon side: k = N / r_spool; equivalent mass at the tendon
    M = J_total k^2 + m_finger; drive force Kt i k eta - F_load; braking uses the
    current limit only (back EMF helps braking, ignored: safe side).
  * Moves are time-optimal rest to rest (bang-bang with the voltage limit),
    the strictest reading of "last 40 deg of closure in 30 ms".
"""
import json
import math
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
OUT = os.path.join(ROOT, "handkit", "actuator.json")

VBUS = 12.0
VPH = VBUS / math.sqrt(3) * 0.95

# --- Motor: iFlight XING2 2207 1855KV (vendor page numbers, read 2026-11-27) ---
KV = 1855.0
R_LL = 0.050  # ohm, "Interphase Resistance: 50mOhm" (1855KV)
KT = 8.27 / KV
R_PH = R_LL / 2
# Rotor inertia: not published. Estimate: N52H arc magnets + steel ring, r 11.25
# to 13.75 mm, 9 mm tall (13.2 g), plus bell cap and the 5 mm shaft: 2.3e-6.
# Total with the cycloid input (eccentric + bearing), reflected disc and spool:
# x 1.25. Checked at +22 % (2.8e-6) too.
J_ROTOR = 2.3e-6
J_FACTOR = 1.25

# --- Stage, spool, limits (this workstream's decisions) ---
RATIO = 6.0
ETA = 0.85
SPOOL_R_FINGER = 0.0085
SPOOL_R_WRIST = 0.006
I_PEAK = 34.0  # A phase, driver limit, I2t budget 1.6 s (motor vendor peak 35.08 A)
# The drivers sit in the elbow cap (second review 2026-11-27): at most 0.25 m of 18 AWG
# (20.9 mOhm/m) plus the crimp per phase lead.
R_LEAD = 0.006
I_CONT = 12.0  # A phase, enclosed-forearm thermal limit (see thermal below)
M_FINGER = 0.03  # kg, finger + tendon reflected at the tendon (generous)
F_LOAD = 8.0  # N, extensor elastic take-up and sheath drag during closure

# Finger tendon excursions (spec.json joint pulleys: MCP 7 mm, PIP 6 mm; DIP is
# passive through the oblique retinacular link, so FDP spans MCP + PIP only).
R_MCP, R_PIP = 0.007, 0.006
X_LAST40 = (R_MCP + R_PIP) * math.radians(40)
X_FULL = R_MCP * math.radians(90) + R_PIP * math.radians(105)


def move_time(k, x, i_max=I_PEAK, j=J_ROTOR):
    m = j * J_FACTOR * k * k + M_FINGER
    dt = 1e-5
    s = v = t = 0.0
    fwd = []
    while s < x and t < 0.5:
        w = v * k
        i = max(0.0, min(i_max, (VPH - (2 / 3) * KT * w) / (R_PH + R_LEAD)))
        a = (KT * i * k * ETA - F_LOAD) / m
        v += a * dt
        s += v * dt
        t += dt
        fwd.append((s, v, t))
    ad = (KT * i_max * k / ETA + F_LOAD) / m
    for s, v, t in fwd:
        if v * v >= 2 * ad * (x - s):
            return t + v / ad, v
    return float("nan"), 0.0


def curve(r_spool, i_lim):
    """Tendon force vs tendon speed at the spool (motor envelope at 12 V)."""
    k = RATIO / r_spool
    w0 = VPH / ((2 / 3) * KT)
    pts = []
    for frac in [0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95, 1.0]:
        w = w0 * frac
        i = max(0.0, min(i_lim, (VPH - (2 / 3) * KT * w) / (R_PH + R_LEAD)))
        pts.append({
            "motor_rpm": round(w * 60 / (2 * math.pi)),
            "spool_rad_s": round(w / RATIO, 2),
            "tendon_m_s": round(w / k, 3),
            "spool_torque_n_m": round(KT * i * RATIO * ETA, 4),
            "tendon_force_n": round(KT * i * k * ETA, 1),
            "phase_current_a": round(i, 2),
        })
    return pts


def ellipse_ok(x, y, z, r, wall=2.5):
    if z <= 88:
        w, d = 95.0, 75.0
    else:
        f = (z - 88) / (265 - 88)
        w, d = 95 - 35 * f, 75 - 35 * f
    a, b = w / 2 - wall, d / 2 - wall
    for t in range(36):
        px = x + r * math.cos(t * math.pi / 18)
        py = y + r * math.sin(t * math.pi / 18)
        if (px / a) ** 2 + (py / b) ** 2 > 1:
            return False
    return True


# Unit length (review 2026-11-27 finding 4): the HK-MD stack (12.5 mm) left the unit for the
# driver bay; only HK-ENC (0.8 mm disc + MT6701) stays on the motor base.
STACK = {
    "spool_and_output_bearing": 9.0,
    "cycloid_stage_with_cam_no_gap": 11.0,
    "motor_body": 19.1,
    "magnet_above_base_face": 0.75,  # 6 x 1.5 mm magnet, 0.75 mm sunk in the circlip recess
    "air_gap": 1.25,
    "mt6701_sop8": 1.75,
    "hk_enc_board": 0.8,
}
LENGTH = 44.0  # sum is 43.65
SHEATH_GAP = 4.0  # mm between units: 3.2 mm PTFE tendon sheath + clearance


def pack3d(dia, length, gap=SHEATH_GAP, wall=2.5, z0=20, zmax=262, seed=0, tries=40):
    """Greedy 3D packing: units anywhere along the forearm (no rows), each axis along the
    forearm, at least `gap` apart where they overlap in z (2 mm end clearance)."""
    import random
    rnd = random.Random(seed)
    ok = [(x, y, z) for z in range(z0, int(zmax - length) + 1, 2) for x in range(-44, 45) for y in range(-34, 35)
          if ellipse_ok(x, y, z, dia / 2, wall) and ellipse_ok(x, y, z + length, dia / 2, wall)]
    best = []
    for t in range(tries):
        if t % 2:
            order = sorted(ok, key=lambda c: (c[2], -abs(c[0]) - abs(c[1]), rnd.random()))
        else:
            order = sorted(ok, key=lambda c: (c[2], rnd.random()))
        placed = []
        for x, y, z in order:
            if all(not (z < pz + length + 2 and pz < z + length + 2 and math.hypot(x - px, y - py) < dia + gap)
                   for px, py, pz in placed):
                placed.append((x, y, z))
        if len(placed) > len(best):
            best = placed
    return sorted(best, key=lambda c: c[2])


# Elbow cap that holds every driver (second review 2026-11-27, option A: the existing 30 mm
# stacks). Owner decision 2026-11-27: 12 units (TAB, the thumb's second motorised axis, is
# unit 12) and option A stays the design. Twelve stacks fill the old 3 x 4 grid with no spare
# and no air path, so the cap takes a fourth layer: 4 layers of 3 stacks, the space of the
# fourth position of each layer left open as the air channel and the harness run. Option B (HK-CAP, two
# 64 x 44 mm boards, handkit/pcb/src/cap.rs) routes clean on 6 layers and stays documented
# as the alternative.
N_UNITS = 12
STACK_D, STACK_H, LAYER_PITCH = 30.0, 12.5, 15.0
PER_LAYER, N_LAYERS = 3, 4
CAP_LAYERS = {"drivers": N_LAYERS * LAYER_PITCH, "bank_hub_fuses": 27.0, "end_plate_and_gland": 8.0}
CAP_WALL = 2.5
CAP_IN = (90.0, 70.0)
# Stack centres in a layer (x across, y front to back, mm from the cap axis): two stacks on
# one side, one on the other; the two open corners beside the single stack (where the fourth
# stack of the old 2 x 2 grid sat) carry the air and the harness. Every other layer is
# mirrored in x, so the open corners alternate sides and the air zigzags through the stacks.
LAYER_XY = [(-13.0, -16.5), (-13.0, 16.5), (17.5, 0.0)]
# Per-channel driver losses, W (docs/handkit/pcb/cap-thermal.md: idle, holding at 12 A, peak
# at 34 A), and the SPEC catch cycle: a catch every 10 s, five flexors at the peak for the
# 1.6 s I2t window then holding; OPP and TAB hold the thumb at 12 A; the rest idle.
CH_IDLE_W, CH_HOLD_W, CH_PEAK_W = 0.42, 2.40, 14.46
N_BURST, N_HOLD = 5, 2


def layer_fit():
    """Smallest margin, mm, between a stack edge and the inner oval, over the layout."""
    a, b = CAP_IN[0] / 2, CAP_IN[1] / 2
    worst = 1e9
    for sx in (1, -1):
        for x, y in LAYER_XY:
            for t in range(360):
                px = sx * x + STACK_D / 2 * math.cos(math.radians(t))
                py = y + STACK_D / 2 * math.sin(math.radians(t))
                # radial distance from the point to the oval, along the ray from the axis
                r = math.hypot(px, py)
                ang = math.atan2(py, px)
                r_oval = 1 / math.sqrt((math.cos(ang) / a) ** 2 + (math.sin(ang) / b) ** 2)
                worst = min(worst, r_oval - r)
    gaps = [math.hypot(x1 - x2, y1 - y2) - STACK_D for i, (x1, y1) in enumerate(LAYER_XY) for (x2, y2) in LAYER_XY[i + 1:]]
    return round(worst, 1), round(min(gaps), 1)


def cap_heat():
    avg_flexor = (1.6 * CH_PEAK_W + 8.4 * CH_HOLD_W) / 10
    n_idle = N_UNITS - N_BURST - N_HOLD
    return {
        "continuous_w": round((N_BURST + N_HOLD) * CH_HOLD_W + n_idle * CH_IDLE_W, 1),
        "spec_cycle_average_w": round(N_BURST * avg_flexor + N_HOLD * CH_HOLD_W + n_idle * CH_IDLE_W, 1),
        "catch_burst_w": round(N_BURST * CH_PEAK_W + N_HOLD * CH_HOLD_W + n_idle * CH_IDLE_W, 1),
    }


CAP_LEN = sum(CAP_LAYERS.values()) + 2 * CAP_WALL
HEAT = cap_heat()
FIT = layer_fit()
ELBOW_CAP = {
    "chosen": "A: the existing HK-MD stacks in a lengthened elbow cap, %d layers of %d stacks at %.0f mm pitch: %d stacks for %d units, no spare (owner decision 2026-11-27)" % (N_LAYERS, PER_LAYER, LAYER_PITCH, N_LAYERS * PER_LAYER, N_UNITS),
    "why": "reuses the three routed boards (0 ERC, 0 DRC, 0 airwires); the twelfth unit (TAB) fills the old 3 x 4 grid, so a fourth layer keeps an open air channel in every layer. Option B (HK-CAP, two 64 x 44 mm boards in the 20 mm cap, handkit/pcb/src/cap.rs) routes clean on 6 layers (docs/handkit/pcb/cap/README.md) but needs 6-layer boards and an aluminium plate for its heat; it stays the documented alternative",
    "envelope": {
        "shape": "same oval as the forearm's proximal end (95 x 75 outside, 90 x 70 inside), extruded",
        "length_mm": round(CAP_LEN, 1),
        "inner_length_mm": round(sum(CAP_LAYERS.values()), 1),
        "outer_section_mm": [95.0, 75.0],
        "inner_section_mm": list(CAP_IN),
        "wall_mm": CAP_WALL,
        "position": "z = %.0f to 20 along the forearm axis: it replaces the old 0..20 cap and adds %.0f mm proximally; the driver layers face the units, which still start at z = 20; the end plate with the gland is the proximal face" % (20 - CAP_LEN, CAP_LEN - 20),
        "arm_length_added_mm": round(CAP_LEN - 20, 1),
        "layers_from_forearm_side_mm": CAP_LAYERS,
        "see": "docs/handkit/pcb/cap-envelope.md",
    },
    "driver_layout": {
        "stack": {"diameter_mm": STACK_D, "height_mm": STACK_H, "mass_g": 6.0},
        "per_layer": PER_LAYER, "layers": N_LAYERS, "layer_pitch_mm": LAYER_PITCH, "stacks": N_LAYERS * PER_LAYER, "spare_slots": N_LAYERS * PER_LAYER - N_UNITS,
        "centres_in_layer_xy_mm": [list(c) for c in LAYER_XY],
        "odd_layers_mirrored_in_x": True,
        "fit_check": "smallest gap between a stack edge and the 90 x 70 inner oval %.1f mm; smallest gap between two stacks of a layer %.1f mm" % FIT,
        "addresses_by_layer_from_forearm_side": [[8, 12, 6], [7, 1, 2], [3, 4, 5], [9, 10, 11]],
        "address_note": "the address is set per firmware image (HK_MD_ADDR=1..12), not by the position, so any stack can take any address; the suggested order puts the thenar units (OPP 8, TAB 12) and FPL 6 on the layer nearest the forearm, where their leads are shortest",
        "mounting": "proposal: one 2 mm printed carrier per layer on the proximal side of its stacks, two diagonal M3 screws per stack through the HK-MD HOLES into heat-set inserts; carriers on three axial ribs of the shell, 15 mm apart (the layers are mirrored, so no rod runs through the stacks of all layers)",
            "lead_channels": "four axial channels 12 mm in diameter at (+-35, +-12), free in every layer, mirrored or not; plus one crescent about 22 mm wide beside the single stack of each layer, on alternating sides; phase leads, encoder ribbons and 12 V pairs run distally through them",
    },
    "bank_hub_fuses_layer": {
        "bank": "6 x 3300 uF 25 V, 16 x 25 mm, standing in a 3 x 2 grid (52 x 34 mm) = 19.8 mF",
        "chopper": "1 ohm 50 W aluminium resistor (about 50 x 16 x 15 mm) on the cap wall + TLV7011 comparator board",
        "fuses": "%d x 10 A ATO on PCB clips, one strip on the bus board (about 70 x 20 mm); the bus board's ground plane is the star point" % N_UNITS,
        "hub": "Pico 2 hub on perfboard (about 55 x 35 x 10 mm) with its RS-485 transceiver, flat on the end plate side",
    },
    "heat_to_reject_w": {
        "continuous": HEAT["continuous_w"],
        "continuous_case": "%d units holding at 12 A (five flexors, OPP, TAB), %d idle" % (N_BURST + N_HOLD, N_UNITS - N_BURST - N_HOLD),
        "spec_cycle_average": HEAT["spec_cycle_average_w"],
        "catch_burst": HEAT["catch_burst_w"],
        "catch_burst_note": "five flexors at 34 A for at most 1.6 s (I2t), absorbed by the stacks' copper and the bank",
        "chopper_per_close_open_cycle_j": 2.2,
        "cooling": "the forearm's two 40 mm fans (mandatory) pull air from the forearm through the cap layers (open corners alternating side per layer) to a vent in the end plate; target stack board temperature under 85 C (driver derates from 100 C on the NTC)",
        "see": "docs/handkit/pcb/cap-thermal.md",
    },
    "connectors_through_the_gland": {
        "gland": "one M20 x 1.5 cable gland (6 to 12 mm clamp) in the end plate",
        "power": "12 V pair, 10 AWG silicone, 1.5 m to the supply box, XT60 (60 A) inside the cap",
        "usb": "USB-C cable to the hub (host link)",
        "estop": "2-wire e-stop loop to the button and the relay in the supply box (24 AWG)",
        "bundle_od_mm": 10.0,
    },
    "inside_the_cap": {
        "per_stack": "18 AWG 12 V pair from its fuse on the bus board; RS-485 ribbon (6-way 1.27 mm: 5V, GND, A, B, RUN, GND) in and out at HK-MD-L, daisy chain hub, stack 1 ... stack 12; 120 ohm termination at the last stack (solder jumper)",
        "bus_order": "hub, then the stacks layer by layer from the end plate side; RS-485 stub length at most 30 mm per stack",
    },
    "inside_the_arm_per_unit": {"phase_leads": "3 x 18 AWG silicone, at most 0.25 m, 6 mOhm with the crimp, twisted", "encoder_ribbon": "6-way 1.27 mm, at most 0.3 m, apart from the phase leads"},
    "mass_g_estimate": {"stacks": 6.0 * N_UNITS, "bank": 66.0, "chopper": 35.0, "hub_and_fuses": 42.0, "bus_board_and_wiring": 45.0, "cap_shell": "CAD"},
}


def main():
    k_f = RATIO / SPOOL_R_FINGER
    t40, v40 = move_time(k_f, X_LAST40)
    tfull, vfull = move_time(k_f, X_FULL)
    t40_hiJ, _ = move_time(k_f, X_LAST40, j=2.8e-6)
    tfull_hiJ, _ = move_time(k_f, X_FULL, j=2.8e-6)
    j_sweep = []
    for mult in (1.0, 1.25, 1.5, 2.0):
        a, _ = move_time(k_f, X_LAST40, j=J_ROTOR * mult)
        b, _ = move_time(k_f, X_FULL, j=J_ROTOR * mult)
        j_sweep.append({"rotor_inertia_x": mult, "last_40deg_ms": round(a * 1e3, 1), "full_flexion_ms": round(b * 1e3, 1),
                        "meets": bool(a <= 0.030 and b <= 0.080)})
    # Regeneration: rotor + stage kinetic energy at the peak of a full flexion, per unit.
    e_kin = 0.5 * J_ROTOR * J_FACTOR * (vfull * k_f) ** 2
    bank_f = 6 * 3300e-6
    v_bank_5_all_returned = math.sqrt(12.0 ** 2 + 2 * 5 * e_kin / bank_f)
    f_peak = KT * I_PEAK * k_f * ETA
    f_cont = KT * I_CONT * k_f * ETA
    k_w = RATIO / SPOOL_R_WRIST
    wrist_pulley_r = 0.014
    wrist_t_peak = KT * I_PEAK * RATIO * ETA * wrist_pulley_r / SPOOL_R_WRIST
    wrist_t_cont = KT * I_CONT * RATIO * ETA * wrist_pulley_r / SPOOL_R_WRIST
    w0 = VPH / ((2 / 3) * KT)
    wrist_max_deg_s = math.degrees(0.5 * w0 / RATIO * SPOOL_R_WRIST / wrist_pulley_r)
    # Wrist: hand 0.27 kg (pass 14: 268.6 g) + 0.15 kg ball, centre 80 mm out.
    i_wrist = 0.42 * 0.08 ** 2 + J_ROTOR * J_FACTOR * (RATIO * wrist_pulley_r / SPOOL_R_WRIST) ** 2
    alpha = (wrist_t_peak - 0.42 * 9.81 * 0.08) / i_wrist
    t_wrist_300 = math.radians(300) / alpha
    pack = pack3d(31.0, LENGTH)
    n_fit = len(pack)
    n_fit_old_53 = len(pack3d(31.0, 53.0))
    n_fit_46 = len(pack3d(31.0, 46.0))

    # Thermal (estimates, see actuator-choice.md): copper loss 1.5 i^2 R_ph.
    p_cont = 1.5 * I_CONT ** 2 * R_PH
    p_peak = 1.5 * I_PEAK ** 2 * R_PH
    p_lead_cont = 1.5 * I_CONT ** 2 * R_LEAD

    vendor = "https://shop.iflight.com/xing2-2207-4s-6s-fpv-motor-unibell-pro1464"
    data = {
        "schema": "handkit-actuator/1",
        "revision": "R5",
        "written_by": "electronics workstream, handkit/pcb/tools/actuator.py",
        "date": "2026-11-27",
        "units": "mm, g, N, N m, A, V, rad/s unless the key says otherwise",
        "summary": ("Muscle unit = iFlight XING2 2207 1855KV FPV outrunner + printed 6:1 "
                    "cycloidal stage + 8.5 mm tendon spool + MT6701 14-bit magnetic encoder "
                    "on the HK-ENC board; each unit's HK-MD driver (RP2354A + DRV8300 + 6 "
                    "N-MOSFETs, FOC at 20 kHz, 34 A peak) sits in the elbow cap (option A, "
                    "4 layers of 3 stacks, see elbow_cap). 12 units (10 in the forearm; OPP and TAB, the two motorised thumb axes, in the thenar), 12 V."),
        "motor": {
            "part": "iFlight XING2 2207 FPV motor Unibell, 1855KV",
            "vendor_url": vendor,
            "kv_rpm_per_v": KV,
            "configuration": "12N14P (7 pole pairs)",
            "interphase_resistance_ohm": R_LL,
            "phase_resistance_ohm_model": R_PH,
            "kt_n_m_per_a_model": round(KT, 6),
            "mass_g_with_wire": 31.6,
            "outer_diameter_mm": 29.08,
            "length_overall_mm": 32.6,
            "shaft_protrusion_mm": 13.5,
            "body_length_mm": 19.1,
            "shaft": "5 mm titanium alloy, solid (not hollow), M5 thread at the prop end",
            "bearings": "NSK 9 x 4 x 4 (vendor: phi9*phi4*4)",
            "mount": "16 x 16 mm, M3 (vendor: 16*16 phi3mm)",
            "vendor_peak_current_a": 35.08,
            "vendor_max_power_w": 841.9,
            "rotor_inertia_kg_m2_estimate": J_ROTOR,
            "rotor_inertia_derivation": "docs/handkit/bom/motor-alternatives.md: 2.1e-6 from assumed 2207 construction (15.9 g rotor), range 1.7e-6 to 2.6e-6; measured at bring-up by r5::ident",
            "drop_in_alternatives": "docs/handkit/bom/motor-alternatives.md (EMAX ECO II 2207 1900KV first, unverified)",
            "price_usd": 17.84,
            "price_note": "single motor, vendor page with 1855KV selected (list 20.99); 4-packs are sold too",
            "verified": {
                "kv": True, "configuration": True, "interphase_resistance": True,
                "mass": True, "dimensions": True, "shaft": True, "bearings": True,
                "mount": True, "peak_current": True, "price": True,
                "rotor_inertia": False, "kt_from_kv": False,
                "amazon_listing": False, "digikey_listing": False, "micro_center_listing": False,
            },
            "verified_on": "2026-11-27, shop.iflight.com (manufacturer store, ships to the US)",
            "unverified_note": ("Amazon (503) and Micro Center (403) refuse automated readers and "
                                "DigiKey lists no FPV outrunner: no listing in a SPEC shop was found "
                                "(2026-11-27). Sold by iFlight's US-shipping store, GetFPV, "
                                "RaceDayQuads, Pyrodrone, RobotShop. SPEC exception asked of the "
                                "owner (docs/handkit/bom/actuator-choice.md). Kt is derived from KV; "
                                "rotor inertia is an estimate: both are measured at bring-up "
                                "(fw-core r5::ident, spin-up and coast-down)."),
        },
        "stage": {
            "type": "single-stage printed cycloidal, 2 discs at 180 deg",
            "ratio": RATIO,
            "efficiency_model": ETA,
            "lobes": 6, "ring_pins": 7,
            "ring_pins_part": "3 x 10 mm hardened steel dowel pins (same kit as the joints)",
            "pin_circle_diameter_mm": 24.0,
            "eccentricity_mm": 0.9,
            "output_pins": "6 x 3 mm dowels through 4.8 mm holes in the discs",
            "input": "eccentric cam clamped on the 5 mm prop shaft by the M5 prop nut",
            "bearings": "2 x 6700ZZ (10 x 15 x 4) on the cam, 1 x 6802ZZ (15 x 24 x 5) output",
            "envelope_diameter_mm": 31.0,
            "length_mm": 11.0,
            "backdrivable": True,
            "verified": {"design": False, "efficiency": False},
            "note": "Geometry is this workstream's proposal; the CAD workstream owns the printed parts and may change it within the envelope and the ratio.",
        },
        "spool": {
            "radius_mm_fingers_thumb": SPOOL_R_FINGER * 1e3,
            "radius_mm_wrist_pronation": SPOOL_R_WRIST * 1e3,
            "wrist_pulley_radius_mm_assumed": wrist_pulley_r * 1e3,
            "grooves": 2,
            "groove_note": "one flexor groove and one antagonist groove (closed loop), or one groove plus a return spring for the EDC whiffletree",
            "tendon": "braided UHMWPE 0.5 mm, 100 lb (spec.json actuation.tendon)",
            "excursion_full_flexion_mm": round(X_FULL * 1e3, 2),
            "excursion_last_40deg_mm": round(X_LAST40 * 1e3, 2),
            "spool_turn_full_flexion_deg": round(math.degrees(X_FULL / SPOOL_R_FINGER), 1),
        },
        "encoder": {
            "part": "MagnTek MT6701CT-STD-R (SOP-8), 14-bit, SSI read at 20 kHz",
            "lcsc": "C3003196",
            "lcsc_url": "https://www.lcsc.com/product-detail/C3003196.html",
            "board": "HK-ENC (docs/handkit/pcb/md/enc): 30 mm 0.8 mm disc (order note: 0.8 mm), MT6701 on the shaft axis, held by the motor's own four M3 screws through the 2.25 mm housing motor plate (12 mm hole on the axis); 6-way 1.27 mm ribbon soldered to J10, at most 0.3 m to HK-MD-L J9 in the elbow cap, routed apart from the phase leads",
            "link_checks": "firmware rejects a frame that fails the CRC-6, jumps more than 0.05 rad from the tracker's prediction or repeats at over 150 rad/s: bridge off for that period, fault after 20 in a row (fw-core r5::encoder, r5::driver)",
            "magnet": "6 x 1.5 mm diametric N52 disc glued on the shaft's bottom end, 0.75 mm sunk in the circlip recess, 1.25 mm air gap to the chip (field strength checked at bring-up from the MT6701 status bits)",
            "stack_mm": {"magnet_above_base": 0.75, "air_gap": 1.25, "chip": 1.75, "board": 0.8},
            "on_motor_shaft": True,
            "spool_angle_resolution_deg": round(360 / 16384 / RATIO, 5),
            "verified": {"part_and_resolution": True, "price": False},
        },
        "driver": {
            "board": "HK-MD muscle driver, designed in ViaForm (handkit/pcb, docs/handkit/pcb/md): two stacked 30 mm 2-layer discs joined by a 1 x 13 1.27 mm header (12.5 mm stack). HK-MD-L: RP2354A, RS-485, LDO, encoder cable pads. HK-MD-P: gate driver, MOSFETs, shunts, amplifiers, 12 V and phase pads.",
            "location": "elbow cap (SPEC 4T, second review 2026-11-27; 12 units since the owner decision of 2026-11-27): 12 stacks in 4 layers of 3 at 15 mm pitch, each behind its own 10 A fuse, bank, chopper and hub in the cap; 3 phase leads (18 AWG silicone, at most 0.25 m, 6 mOhm) and one encoder ribbon (at most 0.3 m) per unit. See elbow_cap.",
            "mcu": "Raspberry Pi RP2354A (RP2350 + 2 MB stacked flash), LCSC C41378174",
            "gate_driver": "TI DRV8300DPWR (TSSOP-20, integrated bootstrap diodes), LCSC C3036056",
            "mosfets": "6 x Diodes DMN3008SFG-7, 30 V, PowerDI3333-8, LCSC C384563",
            "current_sense": "2 low-side 2 mOhm 1206 shunts (LCSC C5127773) + 2 x INA181A1 gain 20 (LCSC C2058943), 1.65 V reference, +-41 A range",
            "temperature": "NTC 10k B3950 0402 (LCSC C525371, RESI TCTR0402F10K0F3950T; second source C49247682) next to the low-side MOSFETs",
            "foc_loop_hz": 20000,
            "peak_phase_current_a": I_PEAK,
            "continuous_phase_current_a": I_CONT,
            "bus": "RS-485 half duplex (THVD1450DGKR VSSOP-8, LCSC C2860896), 6 Mbit/s, daisy chain to the HK-HUB (Pico 2) in the elbow cap; 1 kHz setpoint broadcast + slotted status replies (every broadcast decoded: fw-core bus::Rx takes the length from the TYPE byte)",
            "estop": "RUN line from the hub through the e-stop NC contact (bridge off in one PWM period) and the hub's 12 V relay",
            "erc_drc": "see docs/handkit/pcb/md/{logic,power,enc}/checks.json and docs/handkit/pcb/README.md",
            "verified": {"design": False, "built": False},
        },
        "performance_fingers": {
            "k_ratio_over_spool_per_m": round(k_f, 1),
            "tendon_force_peak_n": round(f_peak, 1),
            "tendon_force_continuous_n": round(f_cont, 1),
            "spool_torque_peak_n_m": round(KT * I_PEAK * RATIO * ETA, 3),
            "spool_torque_continuous_n_m": round(KT * I_CONT * RATIO * ETA, 3),
            "no_load_tendon_speed_m_s": round(w0 / k_f, 2),
            "last_40deg_ms_rest_to_rest": round(t40 * 1e3, 1),
            "full_flexion_ms_rest_to_rest": round(tfull * 1e3, 1),
            "last_40deg_ms_if_inertia_plus_22pct": round(t40_hiJ * 1e3, 1),
            "full_flexion_ms_if_inertia_plus_22pct": round(tfull_hiJ * 1e3, 1),
            "peak_tendon_speed_full_flexion_m_s": round(vfull, 2),
            "peak_motor_rpm_full_flexion": round(vfull * k_f * 60 / (2 * math.pi)),
            "targets": {"last_40deg_ms": 30, "full_flexion_ms": 80, "tendon_force_peak_n": 60},
            "meets_targets": bool(t40 <= 0.030 and tfull <= 0.080 and f_peak >= 60 and t40_hiJ <= 0.030),
            "rotor_inertia_sensitivity": j_sweep,
            "rotor_inertia_note": "Model (bang-bang, 34 A, 31 mOhm with the short lead). The firmware SIL (fw-core tests/r5_loop.rs closure_time_against_rotor_inertia, drivers and plant at the same J) gives 21.8 / 24.0 / 26.5 / 33.3 ms for the last 40 deg at 1 / 1.25 / 1.5 / 2 x. Past about 1.7 x the last-40-deg target fails: measure J at bring-up (fw-core r5::ident); if it is over 1.6 x, a 7.5 mm spool restores the margin at 103 N peak pull.",
            "fingertip_force_n": {"ratio_tip_per_tendon": [0.12, 0.14], "at_peak_cap_90n": [10.8, 12.6], "after_1_5_s_hold_cap_40n": [4.8, 5.6],
                                  "note": "curled index (review 2026-11-27 finding 6). The catch hold runs at the 90 N peak cap for 1.5 s, then the hold cap; I2t ends at 12 A (32 N)."},
            "impact_peak_tendon_n_sil": {"rotor_inertia_x1": 138.8, "x1_25": 151.8, "x1_5": 159.7, "x2": 168.0},
            "impact_design_load_n": 170.0,
            "impact_note": "Full-speed closure (0.94 m/s at the spool) into a rigid object: the rotor's momentum (1.43 kg reflected) on the series tendon gives a transient over the 90 N current cap that no current can stop. Measured in the SIL: 138.8 N nominal, 168.0 N at 2 x J. The firmware brakes at the impact and the steady pull is 81 N, under the cap. Design load 170 N (fw-core r5::F_IMPACT_DESIGN, asserted in tests/r5_loop.rs): tendon, knots, spool pin, stage and anchor take 170 N with a factor of 2 (340 N; line of at least 680 N break at a 50 % knot). FEA load case: docs/handkit/fea/load_cases-input.json.",
        },
        "performance_wrist": {
            "wrist_torque_peak_n_m": round(wrist_t_peak, 2),
            "wrist_torque_continuous_n_m": round(wrist_t_cont, 2),
            "wrist_speed_at_half_no_load_deg_s": round(wrist_max_deg_s),
            "time_to_300_deg_s_ms_with_ball": round(t_wrist_300 * 1e3, 1),
            "wrist_pulley_radius_mm": wrist_pulley_r * 1e3,
            "target_deg_s": 300,
            "meets_target": bool(wrist_max_deg_s >= 300 and t_wrist_300 < 0.03),
        },
        "torque_speed_curve_fingers_peak": curve(SPOOL_R_FINGER, I_PEAK),
        "torque_speed_curve_fingers_continuous": curve(SPOOL_R_FINGER, I_CONT),
        "torque_speed_curve_wrist_peak": curve(SPOOL_R_WRIST, I_PEAK),
        "thermal": {
            "driver_location": "elbow cap (second review 2026-11-27): about %.0f W of driver loss continuous (seven units holding at 12 A, five idle; elbow_cap.heat_to_reject_w), on the path of the forearm fans" % HEAT["continuous_w"],
            "lead_loss_w_continuous_per_unit": round(p_lead_cont, 2),
            "six_units_holding_at_i_cont_w_in_forearm": round(6 * p_cont, 1),
            "forearm_air_rise_k": {"no_fans_0_6_w_per_k": round(6 * p_cont / 0.6), "two_40mm_fans_5_5_w_per_k": round(6 * p_cont / 5.5, 1)},
            "fans": "mandatory; forearm air checked by the hub's thermal model",
            "copper_loss_w_continuous": round(p_cont, 2),
            "copper_loss_w_peak": round(p_peak, 1),
            "motor_thermal_capacity_j_per_k_estimate": 14.0,
            "motor_to_air_k_per_w_estimate_enclosed": 10.0,
            "winding_limit_c": 120, "derate_start_c": 80, "hold_only_c": 100,
            "verified": False,
        },
        "mass_per_unit_g": {
            "motor": 31.6, "hk_enc_board_populated_estimate": 1.2, "stage_printed_estimate": 7.0,
            "stage_bearings_and_pins_estimate": 9.0, "spool_estimate": 2.0, "magnet": 0.3,
            "housing": "CAD (part of the forearm spine)",
            "total_estimate": 51.1,
            "off_unit": "HK-MD stack about 6 g in the elbow cap; 3 phase leads + ribbon per unit, about 25 g per metre (0.25 m)",
        },
        "envelope": {
            "shape": "cylinder, axis along the forearm, tendon leaves the spool radially then turns distal over a 3 mm pin",
            "diameter_mm": 31.0,
            "length_mm": LENGTH,
            "stack_mm": STACK,
            "stack_sum_mm": round(sum(STACK.values()), 2),
            "forearm_fit": {
                "method": "greedy 3D packing (units anywhere along the forearm, not in rows) of 31 x 44 mm cylinders in the R5 oval forearm (95 x 75 at 88 mm, 60 x 40 at the wrist, 2.5 mm wall) from z = 20 mm (elbow cap 0..20), 4 mm between units for the tendon sheaths, 2 mm between unit ends",
                "units_that_fit": n_fit,
                "centres_xyz_mm": pack,
                "units_that_fit_if_53mm_driver_on_unit": n_fit_old_53,
                "units_that_fit_if_46mm": n_fit_46,
                "needed_in_forearm": 10,
                "needed_total": N_UNITS,
                "needed_outside_forearm": ["OPP", "TAB"],
                "note": "With the driver off the unit, 10 units of 31 x 44 fit with 4 mm sheath gaps: the ten forearm units. OPP and TAB (the two motorised thumb axes) go to the thenar eminence and the palm; whether both fit there is a CAD check. No forearm slot spare: the 44 mm length and the 31 mm diameter are hard limits.",
            },
            "cad_notes": [
                "Unit envelope is now 31 x 44 mm (was 46, then 48). The 1 mm gap between the motor and the cycloid stage is gone: the cam clamps on the prop shaft inside the stage.",
                "Motor mount: the motor's four M3 holes (16 x 16) take M3 x 8 screws through HK-ENC (0.8 mm) and the housing motor plate (2.25 mm thick, 12 mm hole on the axis) into the motor: the plate is clamped between motor base and HK-ENC. Magnet 6 x 1.5 mm sunk 0.75 mm in the circlip recess, air gap 1.25 mm, board top 2.25 mm below the motor base. HK-ENC must not touch motor metal except through the plate (isolate its ground from the frame).",
                "No driver board on the unit: route per unit 3 phase leads (18 AWG silicone, 2.0 mm OD, twisted) and one 6-way 1.27 mm ribbon (7.6 x 0.9 mm) from the motor base to the elbow cap, ribbons apart from the phase leads (other side of the unit field); the whole bundle (about 20 mm round at the cap) stays inside the arm.",
                "4 mm between units: in the unit field the tendons run in 3.2 mm OD PTFE guide tubes (1.6 mm bore); the R3 4 mm shift housing starts at the distal end of the unit field (with 4.5 or 5 mm gaps only 9 units fit). OPP and TAB units in the thenar eminence (TAB: CAD to place, possibly in the palm under the index metacarpal).",
                "Tendon design impact load 170 N (fw-core SIL up to 2 x rotor inertia): line, knots, spool pin, stage and anchor take 170 N with a factor of 2 (line of at least 680 N break). FEA load case in docs/handkit/fea/load_cases-input.json.",
                "Wrist flexion pulley radius 14 mm (was 18): 1.8 N m peak, 300 deg/s reached in about 12 ms.",
                "Elbow cap holds every driver (see elbow_cap): build the cap around elbow_cap.envelope; the only things crossing the elbow are a 10 AWG 12 V pair, a USB-C cable and the e-stop pair through one M20 gland.",
            ],
        },
        "units": [
            {"id": 1, "name": "FDP2", "spool_r_mm": 8.5, "job": "index flexor"},
            {"id": 2, "name": "FDP3", "spool_r_mm": 8.5, "job": "middle flexor"},
            {"id": 3, "name": "FDP4", "spool_r_mm": 8.5, "job": "ring flexor"},
            {"id": 4, "name": "FDP5", "spool_r_mm": 8.5, "job": "little flexor"},
            {"id": 5, "name": "EDC", "spool_r_mm": 8.5, "job": "finger extensor, whiffletree of 4"},
            {"id": 6, "name": "FPL", "spool_r_mm": 8.5, "job": "thumb flexor"},
            {"id": 7, "name": "EPL", "spool_r_mm": 8.5, "job": "thumb extensor"},
            {"id": 8, "name": "OPP", "spool_r_mm": 8.5, "job": "thumb opposition"},
            {"id": 9, "name": "WFX", "spool_r_mm": 6.0, "job": "wrist flexion/extension pair"},
            {"id": 10, "name": "WDV", "spool_r_mm": 6.0, "job": "wrist deviation pair"},
            {"id": 11, "name": "PRO", "spool_r_mm": 6.0, "job": "pronation/supination"},
            {"id": 12, "name": "TAB", "spool_r_mm": 8.5, "job": "thumb abduction/adduction, the thumb's second motorised axis (owner decision 2026-11-27); same unit as the others, finger spool; placed in the thenar with OPP, CAD to confirm (docs/handkit/pcb/cap-envelope.md)"},
        ],
        "supply": {
            "voltage_v": 12.0,
            "psu": "Mean Well RSP-750-12 (12 V 62.5 A, 750 W), behind an ideal diode (LM74700-Q1 + 40 V N-MOSFET) so regeneration never reaches its output",
            "psu_price_usd_unverified": "about 186 to 211 (DigiKey 1866-4290-ND per search snippets; DigiKey refused the reader)",
            "bus_bank": "6 x 3300 uF 25 V low-ESR aluminium electrolytics = 19.8 mF in the elbow cap, plus one 220 uF polymer per stack at HK-MD-P J1",
            "supply_path": "RSP-750-12 in a box off the hand, ideal diode and e-stop relay in the box, 1.5 m of 10 AWG pair (10 mOhm loop) to the cap's XT60",
            "undervoltage_policy": "each driver folds its motoring current back from 10 V to zero at 8 V; under 7 V the bridge is off and the unit rides through (no fault, no re-homing, logic on the hub's 5 V) and resumes at 7.5 V (fw-core r5::driver V_FOLD, V_MIN)",
            "brake_chopper": "TLV7011 comparator + logic-level N-MOSFET + 1 ohm 50 W aluminium resistor across the bus, on at 15.0 V, off at 14.5 V",
            "firmware_regen_limit": "each driver scales its braking q current to zero from 14.5 to 16.5 V and burns up to 20 A of d current in the copper (fw-core r5::driver::regen_limit); trip at 18 V",
            "hub_supply_budget_a": 55.0,
            "per_unit_fuse": "10 A ATO blade (Littelfuse 0287010.PXCN) per unit on a fuse strip on the cap's bus board, short 18 AWG pair per stack",
            "ground": "star point on the cap's bus board; each unit's ribbon carries signal ground only (its 12 V return is the driver's own pair, all in the cap); HK-ENC ground isolated from the motor frame",
            "regen_energy_j_per_unit_full_flexion_kinetic": round(e_kin, 3),
            "bank_voltage_if_5_units_return_all_kinetic_energy_v": round(v_bank_5_all_returned, 2),
            "sil_bus_min_max_v": {
                "5_units_nominal_elbow_bus_with_hub": [10.78, 15.01],
                "6_units_2x_inertia_50_mohm_supply_path": [9.33, 15.02],
                "j_x1_1": [10.67, 15.02], "6_units": [10.36, 15.04], "50_mohm": [9.37, 15.01],
                "7_units_flexors_opp_tab": [9.96, 15.04], "7_units_2x_inertia_50_mohm_supply_path": [9.24, 15.03],
                "note": "fw-core tests/r5_loop.rs, hub budget in the loop, frames through bus::Rx; no unit reaches the 8 V foldback zero or the 7 V ride-through"},
            "supply_peak_a_5_units_nominal_sil": 61.1,
            "see": "docs/handkit/pcb/power.md",
        },
        "elbow_cap": ELBOW_CAP,
        "price_usd_per_unit_estimate": {"motor": 17.84, "hk_md_stack_assembled": 16.3, "hk_enc_assembled": 3.0, "stage_hardware": 6.0, "magnet": 0.3, "leads_and_ribbon": 2.5, "total": 45.94},
    }
    with open(OUT, "w") as f:
        json.dump(data, f, indent=2)
        f.write("\n")
    pf = data["performance_fingers"]
    print(f"k={k_f:.1f}/m  Fpeak={f_peak:.1f} N  Fcont={f_cont:.1f} N")
    print(f"last 40 deg {pf['last_40deg_ms_rest_to_rest']} ms (J+22%: {pf['last_40deg_ms_if_inertia_plus_22pct']}),"
          f" full {pf['full_flexion_ms_rest_to_rest']} ms (J+22%: {pf['full_flexion_ms_if_inertia_plus_22pct']})")
    print(f"wrist peak {wrist_t_peak:.2f} N m, cont {wrist_t_cont:.2f}, {wrist_max_deg_s:.0f} deg/s at half speed, 300 deg/s in {t_wrist_300*1e3:.1f} ms")
    print(f"fit: {n_fit} units of 31 x {LENGTH:.0f} (53 mm: {n_fit_old_53}, 46 mm: {n_fit_46}); losses {p_cont:.1f} W cont, {p_peak:.1f} W peak")
    print("inertia sweep:", j_sweep)
    print(f"regen {e_kin:.3f} J per unit, 5 units all returned: {v_bank_5_all_returned:.2f} V")
    print("meets fingers:", pf["meets_targets"], " wrist:", data["performance_wrist"]["meets_target"])
    print("wrote", OUT)


if __name__ == "__main__":
    sys.exit(main())
