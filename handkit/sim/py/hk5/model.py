"""R5 hand + forearm MJCF: 12 muscle units on spatial tendons over the CAD routing, series
elastic flexors, passive abduction ligaments, DIP = 0.7 PIP, soft TPU pads, forearm fixed at
the elbow (no arm, no stand).

Frames: world Z up, the thrower on +X. The forearm stands up from the elbow with the palm
facing +X at neutral pronation (hand frame SPEC 6: +Z distal, +Y dorsal, +X radial; so
hand +X = world +Y, hand +Y = world -X). Lengths m, angles rad.
"""
from __future__ import annotations

import math

import os

import numpy as np

from .cad import Cad
from .params import DEG, FINGERS, UNITS, Hand, load_actuator

# Segment lengths (m), SPEC 2, used when the CAD lacks them, and phalanx radii (half
# thickness, SPEC 2: 18 to 20 mm at the fingers, widths of the table).
SEG = {
    "index": (0.0504, 0.0272, 0.0224, 0.0098),
    "middle": (0.0526, 0.0323, 0.0245, 0.0098),
    "ring": (0.0492, 0.0314, 0.0233, 0.0094),
    "little": (0.0391, 0.0222, 0.0207, 0.0085),
}
THUMB = (0.0387, 0.0372, 0.0300, 0.0105)


def quat_from_R(R):
    R = np.asarray(R, float)
    t = np.trace(R)
    if t > 0:
        s = math.sqrt(t + 1.0) * 2
        w, x, y, z = 0.25 * s, (R[2, 1] - R[1, 2]) / s, (R[0, 2] - R[2, 0]) / s, (R[1, 0] - R[0, 1]) / s
    elif R[0, 0] > R[1, 1] and R[0, 0] > R[2, 2]:
        s = math.sqrt(1.0 + R[0, 0] - R[1, 1] - R[2, 2]) * 2
        w, x, y, z = (R[2, 1] - R[1, 2]) / s, 0.25 * s, (R[0, 1] + R[1, 0]) / s, (R[0, 2] + R[2, 0]) / s
    elif R[1, 1] > R[2, 2]:
        s = math.sqrt(1.0 + R[1, 1] - R[0, 0] - R[2, 2]) * 2
        w, x, y, z = (R[0, 2] - R[2, 0]) / s, (R[0, 1] + R[1, 0]) / s, 0.25 * s, (R[1, 2] + R[2, 1]) / s
    else:
        s = math.sqrt(1.0 + R[2, 2] - R[0, 0] - R[1, 1]) * 2
        w, x, y, z = (R[1, 0] - R[0, 1]) / s, (R[0, 2] + R[2, 0]) / s, (R[1, 2] + R[2, 1]) / s, 0.25 * s
    q = np.array([w, x, y, z])
    return q / np.linalg.norm(q)


def v(*a):
    return " ".join(f"{x:.6g}" for x in (a[0] if len(a) == 1 else a))


class Builder:
    def __init__(self, hand: Hand | None = None, cad: Cad | None = None):
        self.h = hand or Hand()
        self.cad = cad or Cad()
        self.act = load_actuator()
        self.notes = []
        # R5 palm ball seat from the CAD (docs/handkit/cad/palm_seat.json): a soft TPU 85A
        # cushion with a conical seat and a heel lip. When present it replaces the
        # placeholder pads, and the palm pad thickness and modulus follow it unless the
        # what-if env vars set them.
        self.seat = None
        # Forearm length from the CAD: the radius link frame sits `radius_off` proximal of the
        # wrist pin (assembly.json forearm_pro origin), and the elbow pivot 43 mm further
        # (265 mm on the exports up to b00df51e, 222 + 43). The candidate 513c681e has the
        # 317 mm forearm (row D by the elbow).
        self.radius_off = 0.222
        jp = self.cad.joint("forearm_pro")
        if jp and jp.get("origin_hand_at_home_m"):
            self.radius_off = -float(jp["origin_hand_at_home_m"][2])
            self.h.forearm_len = self.radius_off + 0.043
        # Rest spread and extension stop from the CAD (export ca9aace2, params.py notes).
        if "HK5_ABD_REST" not in os.environ:
            for f in FINGERS:
                j = self.cad.joint(f"{f}_abd")
                if j and j.get("passive_rest_deg") is not None:
                    self.h.abd_rest_deg[f] = float(j["passive_rest_deg"])
        if "HK5_ABD_LIM" not in os.environ:
            for f in FINGERS:
                j = self.cad.joint(f"{f}_abd")
                if j and j.get("limits_deg") and self.h.abd_rest_deg[f] > self.h.abd_lim_deg[f] - 5:
                    self.h.abd_lim_deg[f] = max(self.h.abd_lim_deg[f], float(j["limits_deg"][1]))
        es = self.cad.a.get("wrist_extension_stop")
        if es and es.get("contact_deg") is not None and es.get("bottom_deg") is not None and "HK5_WFLEX_EXT" not in os.environ and os.environ.get("HK5_EXT_STOP", "1") != "0":
            # HK5_EXT_STOP_X / _Y: what-if scales on the travel (deg, the bottom moves with it)
            # and the torque, for sizing the bumper on training throws (two rings in series:
            # X 2, Y 1).
            sx = float(os.environ.get("HK5_EXT_STOP_X", "1"))
            sy = float(os.environ.get("HK5_EXT_STOP_Y", "1"))
            law = [(float(r["deg_past_contact"]) * sx, float(r["torque_n_m"]) * sy) for r in es["squeeze_law"]]
            c0, b0 = float(es["contact_deg"]), float(es["bottom_deg"])
            self.h.ext_stop = {"contact_deg": c0, "bottom_deg": c0 + (b0 - c0) * sx, "law": law}
            self.h.wrist_ext_stop_deg = self.h.ext_stop["bottom_deg"]
            self.notes.append(f"wrist extension stop from the CAD: O-ring contact {es['contact_deg']} deg, hard {es['bottom_deg']} deg")
        # Wrist loop radii from the CAD (tendons.json crosses_at_home, 2026-11-28): the WFX
        # and WDV pairs wrap rods on the carpus, so the moment arm the WFX unit drives through
        # is the CAD one (14.5 / 14.6 mm on 8e8f9e73, was the 12 mm placeholder). The wrist
        # budget in catch.py reads its capacity from this radius. HK5_WRIST_R_CAD=0 keeps 12 mm.
        self.h.r_wdv = self.h.r_wrist
        tj = getattr(self.cad, "tendons", None)
        if tj and os.environ.get("HK5_WRIST_R_CAD", "1") != "0":
            arms = {t.get("name"): {c["joint"]: abs(float(c["moment_arm_mm"])) for c in t.get("crosses_at_home") or [] if "moment_arm_mm" in c}
                    for t in tj.get("tendons", [])}
            def pair(a, b, joint):
                v = [arms.get(n, {}).get(joint) for n in (a, b)]
                v = [x for x in v if x]
                return sum(v) / len(v) / 1000.0 if v else None
            rw = pair("wfx_flexor", "wfx_extensor", "wrist_flex")
            rd = pair("wdv_radial", "wdv_ulnar", "wrist_dev")
            if rw:
                self.h.r_wrist = rw
            self.h.r_wdv = rd or self.h.r_wrist
            self.notes.append(f"wrist loop radii from tendons.json: WFX {self.h.r_wrist * 1000:.1f} mm, WDV {self.h.r_wdv * 1000:.1f} mm")
        # Tendon paths from the CAD (tendons.json branches, 2026-11-28): every site and wrap
        # cylinder in its link frame, as MuJoCo sites and wrap geoms on the hk5 bodies, for
        # FDP, FPL, EPL and the four EDC slips. The unit slider starts at the CAD spool site
        # and pulls along the first segment. On by default since 2026-11-28 (validated by hk5.tendoncheck on 45c5fc18); HK5_TENDON_CAD=0 keeps the hand-placed sites.
        self.cad_paths = {}
        self.cad_items = {}
        self.cad_spool = {}
        if tj and os.environ.get("HK5_TENDON_CAD", "1") != "0":
            self._cad_tendons(tj)
        # CAD part meshes as the contact geometry (meshes.py), default on; HK5_MESH=0 keeps
        # the primitive stand-ins (capsules, boxes, ellipsoids) of the earlier passes.
        self.meshes = None
        self.assets = []
        # geom name -> (material, contact segment): read by plant.py / contact.py.
        self.geom_info = {}
        if os.environ.get("HK5_MESH", "1") != "0":
            from .meshes import load_parts
            got = load_parts(self.cad.a)
            if "palm_pad" in got and "index_proximal" in got:
                self.meshes = got
        sp = os.path.join(os.path.dirname(self.cad.path), "palm_seat.json")
        if os.path.exists(sp) and os.environ.get("HK5_NO_SEAT") is None:
            import json as _json
            self.seat = _json.load(open(sp))
            st = self.seat
            t = math.tan(st["slope_deg"] * DEG)
            rho = 0.0335 * math.sin(st["slope_deg"] * DEG) * 1000.0
            depth = max(0.0, (st["seat_radius_mm"] - math.hypot(rho, st["apex_round_mm"])) * t)
            if os.environ.get("HK5_PAD_T_PALM") is None:
                self.h.pad_t_palm = (st["rim_t_mm"] - depth) / 1000.0
            if os.environ.get("HK5_PALM_E") is None:
                # TPU 85A at 12 % gyroid: about 0.6 MPa effective (assumption: solid 85A about
                # 12 MPa secant, gyroid E* ~ E rho^1.5; a press test on a coupon fixes it).
                self.h.palm_E = float(os.environ.get("HK5_SEAT_E", "0.6e6"))

    # -- helpers -------------------------------------------------------------------------
    def jframe(self, name, default_origin, default_axis, default_lim, default_R=None):
        j = self.cad.joint(name)
        if j:
            return (j["origin_in_parent_m"], j["axis_in_joint_frame"], j["limits_deg"], j["rotation_in_parent"])
        self.notes.append(f"{name}: not in the CAD, SPEC fallback")
        return (default_origin, default_axis, default_lim, default_R or [[1, 0, 0], [0, 1, 0], [0, 0, 1]])

    def inertial(self, link, mass, com, diag):
        got = self.cad.link_inertial(link)
        if got:
            m, c, I = got
            return f'<inertial pos="{v(c)}" mass="{m:.6g}" fullinertia="{v(I)}"/>'
        return f'<inertial pos="{v(com)}" mass="{mass:.6g}" diaginertia="{v(diag)}"/>'

    def body_open(self, name, pos, R=None, extra=""):
        q = quat_from_R(R) if R is not None else None
        qs = f' quat="{v(q)}"' if q is not None else ""
        tag = f'<body name="{name}" pos="{v(pos)}"{qs} {extra}>'
        items = getattr(self, "cad_items", {}).get(name)
        return tag if not items else "\n".join([tag] + items)

    # -- build ---------------------------------------------------------------------------
    def xml(self) -> str:
        h, a = self.h, self.act
        out = []
        P = out.append
        P('<mujoco model="handkit_r5">')
        P('<compiler angle="radian" autolimits="true"/>')
        P('<option timestep="0.00025" integrator="implicitfast" cone="elliptic" impratio="10" gravity="0 0 -9.81" density="0" viscosity="0"/>')
        P('<size memory="64M"/>')
        P("<default>")
        P('  <joint damping="0.002" armature="0.00001" solreflimit="0.004 1"/>')
        P('  <geom contype="1" conaffinity="2" condim="3" solmix="1" margin="0" gap="0"/>')
        P('  <site size="0.0012" rgba="0.9 0.6 0.1 1"/>')
        P('  <tendon width="0.0008" rgba="0.95 0.95 0.95 1"/>')
        # Soft TPU pads (finger skins and palm pads) and hard PETG shells. solref and solimp
        # are set per episode by contact.py (pad law calibrated against the TPU layer model).
        P(f'  <default class="pad"><geom friction="{h.mu_pad} 0.005 0.0002" rgba="0.55 0.56 0.58 1" condim="6" priority="1"/></default>')
        P(f'  <default class="shell"><geom friction="{h.mu_shell} 0.005 0.0002" rgba="0.12 0.12 0.13 1" condim="4" priority="1"/></default>')
        P('  <default class="wrap"><geom contype="0" conaffinity="0" group="3" rgba="0.3 0.3 0.9 0.3"/></default>')
        P('  <default class="ghost"><geom contype="0" conaffinity="0" group="2" rgba="0.2 0.2 0.22 0.4"/></default>')
        P("</default>")
        asset_at = len(out)
        P("")
        P("<worldbody>")
        P('<light pos="0.6 -0.6 2.0" dir="-0.3 0.3 -1" diffuse="0.8 0.8 0.8"/>')
        P('<geom name="floor" type="plane" size="3 3 0.05" contype="1" conaffinity="2" friction="0.8 0.005 0.0001" rgba="0.8 0.8 0.78 1"/>')
        # Elbow cap: fixed to the world (the bench mount). The forearm turns in it (PRO).
        Rz90 = [[0, -1, 0], [1, 0, 0], [0, 0, 1]]
        if h.forearm_tilt_deg:
            # Forearm tilted from vertical toward the thrower (+X) about world Y, turned half a
            # turn about its axis first so the palm faces up at neutral pronation (a palm-up
            # basket catch; the wrist extends to face the incoming ball).
            ct, st = math.cos(h.forearm_tilt_deg * DEG), math.sin(h.forearm_tilt_deg * DEG)
            Ry = np.array([[ct, 0, st], [0, 1, 0], [-st, 0, ct]])
            Rz180 = np.diag([-1.0, -1.0, 1.0])
            Rz90 = (Ry @ Rz180 @ np.array(Rz90, float)).tolist()
        ev = h.elbow_variant
        ez = h.elbow_height
        if ev:
            # Elbow study: humerus (B: humeral rotation) and elbow link (flexion) at the pivot.
            rg = h.elbow_range_deg * DEG
            jd = f'damping="0.05" armature="{h.elbow_armature:.6g}"'
            P(f'<body name="humerus" pos="0 0 {ez}">')
            P('<inertial pos="0 0 0" mass="0.01" diaginertia="1e-6 1e-6 1e-6"/>')
            if ev == "B":
                P(f'<joint name="humeral" type="hinge" axis="0 0 1" range="{-rg:.5f} {rg:.5f}" {jd}/>')
            P('<body name="elbow_link" pos="0 0 0">')
            P('<inertial pos="0 0 0" mass="0.01" diaginertia="1e-6 1e-6 1e-6"/>')
            P(f'<joint name="elbow_flex" type="hinge" axis="0 1 0" range="{-rg:.5f} {rg:.5f}" {jd}/>')
            ez = 0.0
        P(self.body_open("elbow", (0, 0, ez), Rz90))
        cad_el = self.cad.link_inertial("elbow") if ev else None
        if cad_el:
            m_, c_, I_ = cad_el
            P(f'<inertial pos="{v(np.array(c_) + self.link_offset("elbow"))}" mass="{m_:.6g}" fullinertia="{v(I_)}"/>')
        else:
            P('<inertial pos="0 0 0" mass="0.15" diaginertia="2e-4 2e-4 2e-4"/>')
        if not self.mesh_geoms(P, "elbow", (0.0, 0.0, h.forearm_len)):
            P('<geom name="elbow_cap" class="shell" type="ellipsoid" size="0.045 0.038 0.03" pos="0 0 0"/>')
        # PRO slider (motor in the elbow cap), drives the pronation loop.
        self.unit_body(P, "PRO", (0.0, 0.0, -0.01), (1, 0, 0))
        P("</body>")
        # Forearm (radius side): turns about the pronation axis, from the radial head at the
        # elbow to the ulnar head at the wrist (12 mm ulnar of centre).
        ax = np.array([-0.012, 0.0, h.forearm_len])
        ax /= np.linalg.norm(ax)
        P(self.body_open("forearm", (0, 0, ez), Rz90))
        P(f'<joint name="pro" type="hinge" axis="{v(ax)}" range="{h.pro_range_deg[0]*DEG:.5f} {h.pro_range_deg[1]*DEG:.5f}" damping="0.01" armature="0.0005"/>')
        cad_fa = self.cad.link_inertial("radius") if ev else None
        if cad_fa:
            m_, c_, I_ = cad_fa
            P(f'<inertial pos="{v(np.array(c_) + self.link_offset("radius"))}" mass="{m_:.6g}" fullinertia="{v(I_)}"/>')
        else:
            # Forearm mass: 11 units (motor 32 g + stage and spool about 20 g), board, shell.
            P('<inertial pos="0 0 0.11" mass="0.95" diaginertia="6.5e-3 6.5e-3 9e-4"/>')
        L = h.forearm_len
        # Human forearm: 95 x 75 belly one third from the elbow, 60 x 40 at the wrist.
        # CAD radius link frame = radius_off proximal of the wrist pin (assembly.json forearm_pro).
        if not self.mesh_geoms(P, "radius", (0.0, 0.0, L - self.radius_off)):
            P(f'<geom name="forearm_belly" class="shell" type="ellipsoid" size="0.0475 0.0375 {0.40*L:.4f}" pos="0 0 {0.36*L:.4f}"/>')
            P(f'<geom name="forearm_distal" class="shell" type="ellipsoid" size="0.030 0.020 {0.32*L:.4f}" pos="0 0 {0.74*L:.4f}"/>')
        # Muscle units at the place of their muscle (SPEC 4T): deep palmar layer (FDP, FPL),
        # dorsal (EDC, EPL), wrist pair on both sides.
        for name, pos in [("FDP2", (0.012, -0.022, 0.10)), ("FDP3", (0.0, -0.024, 0.10)), ("FDP4", (-0.012, -0.022, 0.10)), ("FDP5", (-0.024, -0.016, 0.10)),
                          ("FPL", (0.024, -0.016, 0.12)), ("EDC", (0.0, 0.022, 0.10)), ("EPL", (0.020, 0.018, 0.13)),
                          ("WFX", (0.0, -0.010, 0.05)), ("WDV", (0.0, 0.010, 0.05)), ("TAB", (0.0, 0.026, 0.17))]:
            self.unit_body(P, name, pos, (0, 0, -1))
        # Tendon guide sites in the forearm: carpal tunnel (palmar) and extensor retinaculum
        # (dorsal), 20 mm proximal of the wrist pin.
        zt = L - 0.020
        for f, x in zip(FINGERS, (0.008, 0.002, -0.004, -0.010)):
            P(f'<site name="ct_{f}" pos="{x} -0.010 {zt}"/>')
            P(f'<site name="ret_{f}" pos="{x} 0.011 {zt}"/>')
        P(f'<site name="ct_fpl" pos="0.012 -0.009 {zt}"/>')
        P(f'<site name="ret_epl" pos="0.016 0.009 {zt}"/>')
        # Wrist.
        o, axf, lim, R = self.jframe("wrist_flex", [0, 0, 0], [1, 0, 0], [-60, 70])
        P(self.body_open("wrist_cross", (0, 0, L), R))
        P(self.inertial("wrist_cross", 0.005, (0, 0, 0.003), (3e-7, 3e-7, 3e-7)))
        P(f'<joint name="wrist_flex" axis="{v(axf)}" range="{h.wrist_ext_stop_deg*DEG:.5f} {h.wrist_flex_deg[1]*DEG:.5f}" damping="0.01" armature="0.0002"/>')
        self.mesh_geoms(P, "carpus")
        o, axd, lim, R = self.jframe("wrist_dev", [0, 0, 0.006], [0, -1, 0], [-20, 30])
        P(self.body_open("palm", o, R))
        P(self.inertial("palm", 0.09, (0, 0, 0.03), (1e-4, 1e-4, 5e-5)))
        P(f'<joint name="wrist_dev" axis="{v(axd)}" range="{h.wrist_dev_deg[0]*DEG:.5f} {h.wrist_dev_deg[1]*DEG:.5f}" damping="0.01" armature="0.0002"/>')
        self.palm(P)
        for f in FINGERS:
            self.finger(P, f)
        self.thumb(P)
        P("</body>")  # palm
        P("</body>")  # wrist_cross
        P("</body>")  # forearm
        if h.elbow_variant:
            P("</body>")  # elbow_link
            P("</body>")  # humerus
        # Ball (size, mass, inertia, friction, contact set per episode).
        P('<body name="ball" pos="1 0 1.2"><freejoint name="ball"/>')
        P('<inertial pos="0 0 0" mass="0.057" diaginertia="2.4e-5 2.4e-5 2.4e-5"/>')
        P('<geom name="ball" type="sphere" size="0.033" contype="2" conaffinity="1" condim="6" solmix="0.000001" friction="0.8 0.003 0.0002" rgba="0.85 0.9 0.2 1"/>')
        P("</body>")
        P("</worldbody>")
        P(self.equalities())
        P(self.tendons_xml())
        P(self.actuators_xml())
        P(self.sensors_xml())
        P("</mujoco>")
        if self.assets:
            out[asset_at] = "<asset>\n" + "\n".join(self.assets) + "\n</asset>"
        return "\n".join(out)

    LINK_BODY = {"radius": "forearm", "carpus": "wrist_cross"}
    CAD_UNIT = {"fdp_index": "FDP2", "fdp_middle": "FDP3", "fdp_ring": "FDP4", "fdp_little": "FDP5", "fpl": "FPL", "epl": "EPL", "edc": "EDC"}

    def link_offset(self, link):
        """hk5 body frame minus CAD link frame (m), as in mesh_geoms."""
        if link == "radius":
            return np.array([0.0, 0.0, self.h.forearm_len - self.radius_off])
        if link == "elbow":
            return np.array([0.0, 0.0, self.h.forearm_len])
        return np.zeros(3)

    def _cad_tendons(self, tj):
        mm = 0.001
        def elem(tn, bi, k, e):
            body = self.LINK_BODY.get(e["link"], e["link"])
            off = self.link_offset(e["link"])
            nm = f"c_{tn}_{bi}_{k}"
            if e["type"] == "site":
                p = np.array(e["pos_link_mm"]) * mm + off
                self.cad_items.setdefault(body, []).append(f'<site name="{nm}" pos="{v(p)}" size="0.0008"/>')
                return f'<site site="{nm}"/>', p, body, None
            c = np.array(e["centre_link_mm"]) * mm + off
            ss = np.array(e["sidesite_link_mm"]) * mm + off
            r = e["radius_mm"] * mm
            self.cad_items.setdefault(body, []).append(
                f'<geom name="{nm}" class="wrap" type="cylinder" size="{r:.5g} 0.004" pos="{v(c)}" zaxis="{v(e["axis_link"])}"/>')
            self.cad_items.setdefault(body, []).append(f'<site name="{nm}_s" pos="{v(ss)}" size="0.0005"/>')
            cp = c + np.array(e["side_link"], float) * r  # contact point on the wrap side
            return f'<geom geom="{nm}" sidesite="{nm}_s"/>', c, body, cp
        for t in tj.get("tendons", []):
            u = self.CAD_UNIT.get(t.get("name"))
            if not u or not t.get("branches"):
                continue
            br = t["branches"]
            tn = t["name"]
            def chain(bi, els):
                out = []
                for k, e in enumerate(els):
                    x = elem(tn, bi, k, e)
                    # MuJoCo needs a site between two wrap geoms: put one midway between the
                    # two contact points (the tendon runs between them, a carpal rod pair).
                    if out and x[3] is not None and out[-1][3] is not None:
                        mid = 0.5 * (out[-1][3] + x[3])
                        nm = f"c_{tn}_{bi}_{k}_m"
                        self.cad_items.setdefault(x[2], []).append(f'<site name="{nm}" pos="{v(mid)}" size="0.0005"/>')
                        out.append((f'<site site="{nm}"/>', mid, x[2], None))
                    out.append(x)
                return out
            trunk = chain(0, br[0]["elements"])
            sp = br[0]["elements"][0]
            if sp["type"] == "site" and sp["link"] == "radius" and len(trunk) > 1:
                p0 = np.array(sp["pos_link_mm"]) * mm + self.link_offset("radius")
                d = trunk[1][1] - p0
                self.cad_spool[u] = (p0, -d / max(np.linalg.norm(d), 1e-9))
                trunk = trunk[1:]
            head = f'<site site="o_{u}"/>'
            if u == "EDC":
                for bi, b in enumerate(br[1:], start=1):
                    els = chain(bi, b["elements"])
                    f = next((e["link"].split("_")[0] for e in b["elements"] if e["link"].split("_")[0] in FINGERS), None)
                    if f:
                        self.cad_paths[f"t_EDC_{f}"] = head + "".join(x[0] for x in trunk + els)
            else:
                self.cad_paths[f"t_{u}"] = head + "".join(x[0] for x in trunk)
        # Thumb loops (TAB on thumb_cmc_abd, OPP on thumb_cmc_flex): drum radius = half the
        # difference of the two strands' dL/dq at home (one spool, two strands).
        arms = {t.get("name"): {c["joint"]: float(c.get("dL_dq_mm_per_rad", 0.0)) for c in t.get("crosses_at_home") or []} for t in tj.get("tendons", [])}
        for (a_, b_, jn, attr) in (("tab_abductor", "tab_adductor", "thumb_cmc_abd", "r_tab"), ("opp_opponens", "opp_reposition", "thumb_cmc_flex", "r_opp")):
            if jn in arms.get(a_, {}) and jn in arms.get(b_, {}):
                net = abs(arms[a_][jn] - arms[b_][jn]) / 2.0 / 1000.0
                if net > 0.0005:
                    setattr(self.h, attr, net)
                    self.notes.append(f"{attr} from tendons.json: {net * 1000:.2f} mm")
        if self.cad_paths:
            self.notes.append(f"tendon paths from tendons.json: {sorted(self.cad_paths)}")

    def unit_body(self, P, name, pos, axis):
        """A muscle unit: the spool's tendon end as a slider whose mass is the rotor inertia
        reflected through the stage onto the spool radius (J N^2 / r^2)."""
        a = self.act
        if name in self.cad_spool:
            pos, axis = self.cad_spool[name]
        P(f'<body name="u_{name}" pos="{v(pos)}">')
        P('<inertial pos="0 0 0" mass="0.001" diaginertia="1e-8 1e-8 1e-8"/>')
        P(f'<joint name="s_{name}" type="slide" axis="{v(axis)}" range="-0.03 0.07" armature="{a.refl_u(UNITS.index(name)) if name in UNITS else a.reflected_mass:.5g}" damping="2.0" frictionloss="{a.gear_friction_n}"/>')
        P(f'<site name="o_{name}" pos="0 0 0"/>')
        P("</body>")

    def mesh_geoms(self, P, link, offset=(0.0, 0.0, 0.0), only=None):
        """The convex pieces of every CAD part on `link` as mesh geoms of the current body
        (vertices in the link frame, shifted by `offset` when the hk5 body frame is not the
        CAD link frame)."""
        from .meshes import geom_prefix
        if self.meshes is None:
            return 0
        n = 0
        off = np.asarray(offset, float)
        for part, info in self.meshes.items():
            if info["link"] != link or (only is not None and part not in only):
                continue
            mat = info["material"]
            cls = "pad" if mat.startswith("tpu") else "shell"
            pre = geom_prefix(part)
            for i, pc in enumerate(info["pieces"]):
                name = f"{pre}_{i}"
                mname = f"m_{part}_{i}"
                vv = (pc + off).ravel()
                self.assets.append(f'<mesh name="{mname}" vertex="{" ".join(f"{x:.6g}" for x in vv)}"/>')
                P(f'<geom name="{name}" class="{cls}" type="mesh" mesh="{mname}"/>')
                self.geom_info[name] = (mat, part)
                n += 1
        return n

    def palm(self, P):
        if self.meshes is not None:
            return self.palm_mesh(P)
        if self.seat is not None:
            return self.palm_seat(P)
        return self.palm_placeholder(P)

    def palm_seat(self, P):
        """The CAD palm (palm_seat.json, palm link frame mm): PETG core box, the conical seat
        as a ring of tilted pad boxes (the ball meets several at once), a centre pad at the
        apex, the flush rim strips round the seat and the heel lip."""
        st = self.seat
        mm = 0.001
        cx, cy, cz = [c * mm for c in st["centre_mm"]]
        core_y = st["core_face_y_mm"] * mm
        rim_y = st["rim_y_mm"] * mm
        R = st["seat_radius_mm"] * mm
        a = st["apex_round_mm"] * mm
        sl = float(os.environ.get("HK5_SEAT_SLOPE", st["slope_deg"])) * DEG
        th = 0.003  # half thickness of each pad box
        P(f'<geom name="palm_shell" class="shell" type="box" size="0.036 0.011 0.030" pos="-0.008 {core_y + 0.011:.4f} 0.036"/>')
        # HK5_SEAT_MODE=flat: one pad box at the seat's mean depth instead of the cone ring
        # (the ring puts the ball on several pad geoms at once, and MuJoCo sums their
        # per-contact stiffness, so the seat is stiffer than the pad law intends).
        if os.environ.get("HK5_SEAT_MODE") == "flat":
            ym = rim_y + 0.5 * (R - a) * math.tan(sl)
            P(f'<geom name="pad_seat_flat" class="pad" type="box" size="{R:.4f} {th:.4f} {R:.4f}" pos="{cx:.4f} {ym + th:.4f} {cz:.4f}"/>')
            N = 0
        else:
            N = 12
        r0, r1 = a, R
        hl = 0.5 * (r1 - r0)
        hw = 0.5 * math.pi * (r0 + r1) / max(N, 1) * 1.15
        t = math.tan(sl)
        for i in range(N):
            ph = 2 * math.pi * i / N
            ux, uz = math.cos(ph), math.sin(ph)
            rm = 0.5 * (r0 + r1)
            ys = rim_y + (R - rm) * t  # cone surface y at rho = rm
            # Box axes: radial (in the palm plane, tilted by the slope), tangential, normal.
            # The seat surface rises (toward +y, the core) going in: radial dir outward goes -y.
            rx = (ux * math.cos(sl), -math.sin(sl), uz * math.cos(sl))
            tx = (-uz, 0.0, ux)
            nx = (rx[1] * tx[2] - rx[2] * tx[1], rx[2] * tx[0] - rx[0] * tx[2], rx[0] * tx[1] - rx[1] * tx[0])
            if nx[1] > 0:
                nx = tuple(-c for c in nx)
                tx = tuple(-c for c in tx)
            # centre: on the surface, moved th into the pad (toward +y side = -n).
            pc = (cx + ux * rm - nx[0] * th, ys - nx[1] * th, cz + uz * rm - nx[2] * th)
            Rm = np.array([rx, tx, nx]).T
            if np.linalg.det(Rm) < 0:
                Rm[:, 1] *= -1
            q = quat_from_R(Rm)
            P(f'<geom name="pad_seat_{i}" class="pad" type="box" size="{hl:.4f} {hw:.4f} {th:.4f}" pos="{v(pc)}" quat="{v(q)}"/>')
        # Centre pad at the apex (rounded apex surface).
        ya = rim_y + (R - a) * t
        P(f'<geom name="pad_seat_c" class="pad" type="cylinder" size="{a:.4f} {th:.4f}" pos="{cx:.4f} {ya + th:.4f} {cz:.4f}" zaxis="0 1 0"/>')
        # Flush rim strips round the seat (palm outline in the palm frame: x -0.045..0.028,
        # z 0.003..0.076).
        def strip(name, x0, x1, z0, z1):
            if x1 - x0 < 0.002 or z1 - z0 < 0.002:
                return
            P(f'<geom name="{name}" class="pad" type="box" size="{(x1-x0)/2:.4f} {th:.4f} {(z1-z0)/2:.4f}" pos="{(x0+x1)/2:.4f} {rim_y + th:.4f} {(z0+z1)/2:.4f}"/>')
        if os.environ.get("HK5_SEAT_RIM") == "ring":
            # Rounded rim: a ring of capsules round the seat edge, top at the rim surface
            # (the CAD rim is a 3 mm smooth blend, not a box edge).
            rc = 0.004
            K = 16
            for i in range(K):
                p0 = 2 * math.pi * i / K
                p1 = 2 * math.pi * (i + 1) / K
                a0 = (cx + R * math.cos(p0), rim_y + rc, cz + R * math.sin(p0))
                a1 = (cx + R * math.cos(p1), rim_y + rc, cz + R * math.sin(p1))
                P(f'<geom name="pad_rim_{i}" class="pad" type="capsule" size="{rc:.4f}" fromto="{v(a0)} {v(a1)}"/>')
            lip = st["lip"]
            ly = lip["centre_y_mm"] * mm
            P(f'<geom name="pad_heel_lip" class="pad" type="capsule" size="{lip["radius_mm"]*mm:.4f}" fromto="{lip["x_mm"][0]*mm:.4f} {ly:.4f} {lip["z_mm"]*mm:.4f} {lip["x_mm"][1]*mm:.4f} {ly:.4f} {lip["z_mm"]*mm:.4f}"/>')
            P(f'<site name="cup" pos="{cx:.4f} {ya:.4f} {cz:.4f}" size="0.002" rgba="0.2 0.8 0.2 1"/>')
            self.palm_common(P)
            return
        if os.environ.get("HK5_SEAT_NORIM"):
            P(f'<site name="cup" pos="{cx:.4f} {ya:.4f} {cz:.4f}" size="0.002" rgba="0.2 0.8 0.2 1"/>')
            self.palm_common(P)
            return
        strip("pad_rim_distal", -0.045, 0.028, cz + R, 0.076)
        strip("pad_rim_ulnar", -0.045, cx - R, 0.003, cz + R)
        strip("pad_rim_radial", cx + R, 0.028, 0.003, cz + R)
        # Thenar and hypothenar eminences (CAD 2026-11-27): soft ellipsoids standing proud of
        # the rim beside the seat.
        for i, e in enumerate(st.get("eminences", [])):
            ec = [c * mm for c in e["centre_mm"]]
            er = [r * mm for r in e["radii_mm"]]
            P(f'<geom name="pad_eminence_{i}" class="pad" type="ellipsoid" size="{v(er)}" pos="{v(ec)}"/>')
        lip = st["lip"]
        ly = lip["centre_y_mm"] * mm
        P(f'<geom name="pad_heel_lip" class="pad" type="capsule" size="{lip["radius_mm"]*mm:.4f}" fromto="{lip["x_mm"][0]*mm:.4f} {ly:.4f} {lip["z_mm"]*mm:.4f} {lip["x_mm"][1]*mm:.4f} {ly:.4f} {lip["z_mm"]*mm:.4f}"/>')
        # Cup point: the seat apex surface.
        P(f'<site name="cup" pos="{cx:.4f} {ya:.4f} {cz:.4f}" size="0.002" rgba="0.2 0.8 0.2 1"/>')
        self.palm_common(P)

    def palm_mesh(self, P):
        """The CAD palm: palm core (PETG) and palm pad (TPU 85A cushion with the seat) as
        their real meshes; cup site at the seat apex of palm_seat.json."""
        self.mesh_geoms(P, "palm")
        st = self.seat
        if st is not None:
            c = [x / 1000.0 for x in st["centre_mm"]]
            P(f'<site name="cup" pos="{c[0]:.4f} {c[1]:.4f} {c[2]:.4f}" size="0.002" rgba="0.2 0.8 0.2 1"/>')
        else:
            P('<site name="cup" pos="-0.006 -0.015 0.032" size="0.002" rgba="0.2 0.8 0.2 1"/>')
        self.palm_common(P)

    def palm_common(self, P):
        for f, x in zip(FINGERS, (0.014, 0.0, -0.013, -0.024)):
            P(f'<site name="pc_{f}" pos="{x} -0.008 0.012"/>')
            P(f'<site name="pd_{f}" pos="{x} 0.011 0.012"/>')
        P('<site name="pc_fpl" pos="0.014 -0.010 0.012"/>')
        # EPL on the CAD path (tendons.json epl, candidate 2026-11-27): palm dorsal_entry, then
        # the thumb_dorsal_channel (after the dorsal carpal rod at x 8.4).
        P('<site name="pd_epl" pos="0.0130 0.0120 0.0110"/>')
        P('<site name="epl_pulley" pos="0.0172 -0.0161 0.0120"/>')
        self.unit_body(P, "OPP", (0.006, -0.004, 0.016), (1, 0, 0))
        P('<site name="opp_pulley" pos="-0.012 -0.009 0.020"/>')

    def palm_placeholder(self, P):
        h = self.h
        # Shell and the cupped pads: thenar, hypothenar, distal palm (SPEC 4T), recessed
        # central pad, so the palm makes a cup.
        P('<geom name="palm_shell" class="shell" type="box" size="0.036 0.011 0.026" pos="-0.008 0.002 0.032"/>')
        tp = h.pad_t_palm
        P(f'<geom name="pad_palm_c" class="pad" type="box" size="0.028 {tp/2:.4f} 0.021" pos="-0.008 {-0.009 - tp/2:.4f} 0.031"/>')
        # `palm_cup` (R5 CAD request 1, sim what-if, 0 = the R5 placeholder palm): thenar and
        # hypothenar eminences and the distal palm ridge stand `palm_cup` proud of the palm
        # centre, and a heel ridge closes the bowl at the wrist crease.
        cup = h.palm_cup
        hp = max(h.heel_proud, cup)
        P(f'<geom name="pad_thenar" class="pad" type="ellipsoid" size="0.015 {0.009 + hp / 2:.4f} 0.019" pos="0.017 {-0.013 - hp / 2:.4f} 0.021"/>')
        P(f'<geom name="pad_hypothenar" class="pad" type="ellipsoid" size="0.011 {0.008 + hp / 2:.4f} 0.021" pos="-0.032 {-0.012 - hp / 2:.4f} 0.028"/>')
        P(f'<geom name="pad_distal_palm" class="pad" type="capsule" size="{0.0075 + cup / 2:.4f}" fromto="-0.038 {-0.0135 - cup / 2:.4f} 0.051 0.022 {-0.0135 - cup / 2:.4f} 0.054"/>')
        if cup > 0:
            P(f'<geom name="pad_heel" class="pad" type="capsule" size="{0.004 + cup / 2:.4f}" fromto="-0.030 {-0.010 - cup / 2:.4f} 0.008 0.010 {-0.010 - cup / 2:.4f} 0.006"/>')
        # Cup point: the centre of the central pad's palmar face.
        P(f'<site name="cup" pos="-0.006 {-0.009 - tp:.4f} 0.032" size="0.002" rgba="0.2 0.8 0.2 1"/>')
        # Wrist guide sites in the palm (palmar carpal arch, dorsal).
        for f, x in zip(FINGERS, (0.014, 0.0, -0.013, -0.024)):
            P(f'<site name="pc_{f}" pos="{x} -0.008 0.012"/>')
            P(f'<site name="pd_{f}" pos="{x} 0.011 0.012"/>')
        P('<site name="pc_fpl" pos="0.014 -0.010 0.012"/>')
        P('<site name="pd_epl" pos="0.020 0.010 0.010"/>')
        # EPL pulley on the radial border near the wrist (Lister's tubercle side): EPL extends
        # and adducts the thumb toward the radial-dorsal side (thumb out of the ball's path).
        P('<site name="epl_pulley" pos="0.032 0.006 0.000"/>')
        # OPP in the thenar eminence (SPEC 4T allows it), pulling from the ulnar palm.
        self.unit_body(P, "OPP", (0.006, -0.004, 0.016), (1, 0, 0))
        P('<site name="opp_pulley" pos="-0.012 -0.009 0.020"/>')

    def finger(self, P, f):
        h = self.h
        pp, mp, dp, r = SEG[f]
        defaults = {
            "index": ([0.0225, 0.0, 0.0566], [0, 1, 0], [[0.998, 0, 0.07], [0, 1, 0], [-0.07, 0, 0.998]]),
            "middle": ([0.0, 0.0005, 0.0596], [0, 1, 0], None),
            "ring": ([-0.0215, -0.001, 0.0556], [0, -1, 0], [[0.998, 0, -0.07], [0, 1, 0], [0.07, 0, 0.998]]),
            "little": ([-0.0402, -0.003, 0.0458], [0, -1, 0], [[0.988, 0, -0.156], [0, 1, 0], [0.156, 0, 0.988]]),
        }[f]
        o, ax, lim, R = self.jframe(f"{f}_abd", defaults[0], defaults[1], [-15, 15], defaults[2])
        abd_lim = h.abd_lim_deg[f]
        rest = h.abd_rest_deg[f] * DEG
        P(self.body_open(f"{f}_knuckle", o, R))
        P(self.inertial(f"{f}_knuckle", 0.007, (0, 0, 0.012), (4e-7, 4e-7, 4e-7)))
        P(f'<joint name="{f}_abd" axis="{v(ax)}" range="{-abd_lim*DEG:.5f} {abd_lim*DEG:.5f}" stiffness="{h.k_abd}" springref="{rest:.5f}" damping="0.004"/>')
        om = self.cad.joint(f"{f}_mcp")
        zm = om["origin_in_parent_m"][2] if om else 0.015
        rf = h.r_fdp
        re = h.r_edc
        # MCP pulleys in the knuckle (FDP palmar, EDC dorsal), A1 pulley site.
        P(f'<geom name="w_{f}_mcp_f" class="wrap" type="cylinder" size="{rf[0]} 0.004" pos="0 0 {zm}" zaxis="1 0 0"/>')
        P(f'<geom name="w_{f}_mcp_e" class="wrap" type="cylinder" size="{re[0]} 0.004" pos="0 0 {zm}" zaxis="1 0 0"/>')
        P(f'<site name="{f}_mcp_fs" pos="0 {-rf[0]-0.004} {zm}"/>')
        P(f'<site name="{f}_mcp_es" pos="0 {re[0]+0.004} {zm}"/>')
        P(f'<site name="{f}_a1" pos="0 {-rf[0]} 0.0"/>')
        P(f'<site name="{f}_hood0" pos="0 {re[0]} 0.0"/>')
        P(self.body_open(f"{f}_proximal", (0, 0, zm)))
        P(self.inertial(f"{f}_proximal", 0.015, (0, 0, pp / 2), (3e-6, 3e-6, 6e-7)))
        P(f'<joint name="{f}_mcp" axis="1 0 0" range="{-10*DEG:.5f} {90*DEG:.5f}" stiffness="{h.k_joint}" damping="{h.b_joint}"/>')
        if not self.mesh_geoms(P, f"{f}_proximal"):
            P(f'<geom name="{f}_pp" class="pad" type="capsule" size="{r:.4f}" fromto="0 0 0.004 0 0 {pp-0.004:.4f}"/>')
        P(f'<site name="{f}_a2" pos="0 {-rf[0]} 0.010"/>')
        P(f'<site name="{f}_a2b" pos="0 {-rf[1]} {pp-0.010:.4f}"/>')
        P(f'<site name="{f}_hood1" pos="0 {re[1]+0.001} {pp-0.010:.4f}"/>')
        P(f'<geom name="w_{f}_pip_f" class="wrap" type="cylinder" size="{rf[1]} 0.004" pos="0 0 {pp}" zaxis="1 0 0"/>')
        P(f'<geom name="w_{f}_pip_e" class="wrap" type="cylinder" size="{re[1]} 0.004" pos="0 0 {pp}" zaxis="1 0 0"/>')
        P(f'<site name="{f}_pip_fs" pos="0 {-rf[1]-0.004} {pp}"/>')
        P(f'<site name="{f}_pip_es" pos="0 {re[1]+0.004} {pp}"/>')
        P(self.body_open(f"{f}_middle", (0, 0, pp)))
        P(self.inertial(f"{f}_middle", 0.008, (0, 0, mp / 2), (8e-7, 8e-7, 2e-7)))
        P(f'<joint name="{f}_pip" axis="1 0 0" range="0 {105*DEG:.5f}" stiffness="{h.k_pip}" springref="{-h.pip_preload_deg*DEG:.5f}" damping="{h.b_joint}"/>')
        if not self.mesh_geoms(P, f"{f}_middle"):
            P(f'<geom name="{f}_mp" class="pad" type="capsule" size="{r*0.95:.4f}" fromto="0 0 0.003 0 0 {mp-0.003:.4f}"/>')
        P(f'<site name="{f}_a4" pos="0 {-rf[2]} {mp*0.5:.4f}"/>')
        # EDC central slip: the CAD site in the dorsal tubercle (tendons.json central_slip,
        # candidate 2026-11-27) when the CAD meshes are loaded.
        slip = (0.0056, 0.0070) if self.meshes else (r * 0.6, 0.006)
        P(f'<site name="{f}_slip" pos="0 {slip[0]:.4f} {slip[1]:.4f}"/>')
        P(f'<geom name="w_{f}_dip_f" class="wrap" type="cylinder" size="{rf[2]} 0.004" pos="0 0 {mp}" zaxis="1 0 0"/>')
        P(f'<site name="{f}_dip_fs" pos="0 {-rf[2]-0.004} {mp}"/>')
        P(self.body_open(f"{f}_distal", (0, 0, mp)))
        P(self.inertial(f"{f}_distal", 0.006, (0, 0, dp / 2), (4e-7, 4e-7, 1e-7)))
        P(f'<joint name="{f}_dip" axis="1 0 0" range="0 {80*DEG:.5f}" stiffness="{h.k_joint}" damping="{h.b_joint}"/>')
        if not self.mesh_geoms(P, f"{f}_distal"):
            P(f'<geom name="{f}_dp" class="pad" type="capsule" size="{r*0.9:.4f}" fromto="0 0 0.003 0 {-0.001} {dp-r*0.9:.4f}"/>')
        P(f'<site name="{f}_ins" pos="0 {-rf[2]} 0.008"/>')
        P(f'<site name="{f}_tip" pos="0 {-r*0.9:.4f} {dp-r*0.9:.4f}" rgba="0.1 0.6 0.9 1"/>')
        P("</body></body></body></body>")

    def thumb(self, P):
        h = self.h
        mc, pp, dp, r = THUMB
        ja = self.cad.joint("thumb_cmc_abd")
        if ja and ja.get("parent") == "palm":
            # R5 CAD (handkit-assembly/r5): palm -> thumb_cmc (passive abduction, TPU band)
            # -> thumb_metacarpal (CMC flexion, driven by the OPP loop: opponens strand flexes,
            # reposition strand extends). Frames, axes and limits as the CAD gives them.
            o, ax, lim, R = self.jframe("thumb_cmc_abd", None, None, None)
            # Motorised by TAB since 2026-11-27 (the CAD gives no passive stiffness then).
            kab = ja.get("stiffness_n_m_per_rad") or 0.0
            P(self.body_open("thumb_cmc", o, R))
            P(self.inertial("thumb_cmc", 0.002, (0, 0, 0.003), (1e-7, 1e-7, 1e-7)))
            P(f'<joint name="thumb_cmc_abd" axis="{v(ax)}" range="{lim[0]*DEG:.5f} {lim[1]*DEG:.5f}" stiffness="{kab}" springref="0" damping="0.004"/>')
            self.mesh_geoms(P, "thumb_cmc")
            o2, ax2, lim2, R2 = self.jframe("thumb_cmc_flex", None, None, None)
            # What-if (cad_requests item 8): a deeper reposition limit, HK5_THUMB_REP_DEG.
            rep = os.environ.get("HK5_THUMB_REP_DEG")
            if rep is not None:
                lim2 = [float(rep), lim2[1]]
            P(self.body_open("thumb_metacarpal", o2, R2))
            P(self.inertial("thumb_metacarpal", 0.014, (0, 0, 0.022), (2e-6, 2e-6, 5e-7)))
            P(f'<joint name="thumb_cmc_flex" axis="{v(ax2)}" range="{lim2[0]*DEG:.5f} {lim2[1]*DEG:.5f}" stiffness="{h.k_thumb_rep}" springref="{lim2[0]*DEG:.5f}" damping="0.004"/>')
            self.thumb_r5 = True
        else:
            o, ax, lim, R = self.jframe("thumb_cmc_flex", [0.024, -0.025, 0.012], [0.51, 0.86, 0.0], [-15, 50],
                                        [[-0.794, 0.471, 0.383], [-0.596, -0.482, -0.643], [-0.119, -0.739, 0.663]])
            P(self.body_open("thumb_cmc", o, R))
            P(self.inertial("thumb_cmc", 0.007, (0, 0, 0.005), (4e-7, 4e-7, 4e-7)))
            P(f'<joint name="thumb_cmc_flex" axis="{v(ax)}" range="{-50*DEG:.5f} {50*DEG:.5f}" stiffness="0.08" springref="{-25*DEG:.5f}" damping="0.004"/>')
            o2, ax2, lim2, R2 = self.jframe("thumb_cmc_abd", [0, 0, 0.009], [-0.376, 0.927, 0.0], [0, 70])
            P(self.body_open("thumb_metacarpal", o2, R2))
            P(self.inertial("thumb_metacarpal", 0.014, (0, 0, 0.022), (2e-6, 2e-6, 5e-7)))
            P(f'<joint name="thumb_cmc_abd" axis="{v(ax2)}" range="0 {70*DEG:.5f}" stiffness="0.08" springref="{10*DEG:.5f}" damping="0.004"/>')
            self.thumb_r5 = False
        o3, _, _, _ = self.jframe("thumb_mcp", [0, 0, 0.0387], [1, 0, 0], [-10, 60])
        zm = o3[2]
        if not self.mesh_geoms(P, "thumb_metacarpal"):
            P(f'<geom name="thumb_mc" class="pad" type="capsule" size="{r*1.05:.4f}" fromto="0 0 0.006 0 0 {zm-0.006:.4f}"/>')
        P(f'<site name="thumb_opp_ins" pos="0.009 -0.006 {zm*0.6:.4f}"/>')
        P(f'<site name="thumb_mc_f" pos="0 -0.009 {zm*0.3:.4f}"/>')
        P(f'<site name="thumb_mc_e" pos="0 0.010 {zm*0.3:.4f}"/>')
        P(f'<site name="thumb_mc_rd" pos="-0.010 0.0 {zm*0.35:.4f}"/>')
        P(f'<geom name="w_thumb_mcp_f" class="wrap" type="cylinder" size="0.008 0.004" pos="0 0 {zm}" zaxis="1 0 0"/>')
        P(f'<geom name="w_thumb_mcp_e" class="wrap" type="cylinder" size="0.007 0.004" pos="0 0 {zm}" zaxis="1 0 0"/>')
        P(f'<site name="thumb_mcp_fs" pos="0 -0.012 {zm}"/>')
        P(f'<site name="thumb_mcp_es" pos="0 0.011 {zm}"/>')
        P(self.body_open("thumb_proximal", (0, 0, zm)))
        P(self.inertial("thumb_proximal", 0.012, (0, 0, 0.018), (1.5e-6, 1.5e-6, 4e-7)))
        P(f'<joint name="thumb_mcp" axis="1 0 0" range="{-10*DEG:.5f} {60*DEG:.5f}" stiffness="{h.k_joint}" damping="{h.b_joint}"/>')
        if not self.mesh_geoms(P, "thumb_proximal"):
            P(f'<geom name="thumb_pp" class="pad" type="capsule" size="{r:.4f}" fromto="0 0 0.004 0 0 {pp-0.004:.4f}"/>')
        P(f'<site name="thumb_pp_f" pos="0 -0.008 {pp*0.5:.4f}"/>')
        P(f'<site name="thumb_pp_e" pos="0 0.009 {pp*0.5:.4f}"/>')
        oi = self.cad.joint("thumb_ip")
        axi = oi["axis_in_joint_frame"] if oi else [0.993, 0, -0.122]
        P(f'<geom name="w_thumb_ip_f" class="wrap" type="cylinder" size="0.006 0.004" pos="0 0 {pp}" zaxis="{v(axi)}"/>')
        P(f'<geom name="w_thumb_ip_e" class="wrap" type="cylinder" size="0.005 0.004" pos="0 0 {pp}" zaxis="{v(axi)}"/>')
        P(f'<site name="thumb_ip_fs" pos="0 -0.010 {pp}"/>')
        P(f'<site name="thumb_ip_es" pos="0 0.009 {pp}"/>')
        P(self.body_open("thumb_distal", (0, 0, pp)))
        P(self.inertial("thumb_distal", 0.008, (0, 0, 0.013), (6e-7, 6e-7, 2e-7)))
        P(f'<joint name="thumb_ip" axis="{v(axi)}" range="{-10*DEG:.5f} {80*DEG:.5f}" stiffness="{h.k_joint}" damping="{h.b_joint}"/>')
        if not self.mesh_geoms(P, "thumb_distal"):
            P(f'<geom name="thumb_dp" class="pad" type="capsule" size="{r*0.95:.4f}" fromto="0 0 0.003 0 -0.001 {dp-r*0.95:.4f}"/>')
        P('<site name="thumb_ins_f" pos="0 -0.006 0.008"/>')
        P('<site name="thumb_ins_e" pos="0 0.008 0.006"/>')
        P(f'<site name="thumb_tip" pos="0 {-r*0.95:.4f} {dp-r*0.95:.4f}" rgba="0.1 0.6 0.9 1"/>')
        P("</body></body></body></body>")

    def equalities(self):
        h = self.h
        s = ["<equality>"]
        for f in FINGERS:
            # Oblique retinacular link: DIP = 0.7 PIP (SPEC 4T).
            s.append(f'<joint joint1="{f}_dip" joint2="{f}_pip" polycoef="0 {h.dip_ratio} 0 0 0" solref="0.002 1"/>')
        s.append("</equality>")
        return "\n".join(s)

    def tendons_xml(self):
        h = self.h
        k_f = 1.0 / (1.0 / h.k_se_flexor + 1.0 / h.k_cable)
        k_e = 1.0 / (1.0 / h.k_se_extensor + 1.0 / h.k_cable)
        # Spring stop (FDP and FPL): a second tendon on the same path, k_cable - k_f, slack until
        # the chain stretch reaches h.se_x_solid(); past it the chain is the line alone.
        k_cb = h.k_cable - k_f
        s = ["<tendon>"]
        for i, f in enumerate(FINGERS):
            u = f"FDP{i+2}"
            path = (f'<site site="o_{u}"/><site site="ct_{f}"/><site site="pc_{f}"/><site site="{f}_a1"/>'
                    f'<geom geom="w_{f}_mcp_f" sidesite="{f}_mcp_fs"/><site site="{f}_a2"/><site site="{f}_a2b"/>'
                    f'<geom geom="w_{f}_pip_f" sidesite="{f}_pip_fs"/><site site="{f}_a4"/>'
                    f'<geom geom="w_{f}_dip_f" sidesite="{f}_dip_fs"/><site site="{f}_ins"/>')
            path = self.cad_paths.get(f"t_{u}", path)
            # springlength set at run time to the dead band [0, rest length + slack].
            s.append(f'<spatial name="t_{u}" stiffness="{k_f:.6g}" damping="5" springlength="0 1">{path}</spatial>')
            if h.se_coil_bind:
                s.append(f'<spatial name="t_{u}_cb" stiffness="{k_cb:.6g}" damping="0" springlength="0 1">{path}</spatial>')
        for f in FINGERS:
            # EDC: one unit, four tendons (whiffletree), each with its hood slack spring.
            s.append(f'<spatial name="t_EDC_{f}" stiffness="{k_e:.6g}" damping="3" springlength="0 1">')
            if f"t_EDC_{f}" in self.cad_paths:
                s.append(self.cad_paths[f"t_EDC_{f}"])
            else:
                s.append(f'<site site="o_EDC"/><site site="ret_{f}"/><site site="pd_{f}"/><site site="{f}_hood0"/>')
                s.append(f'<geom geom="w_{f}_mcp_e" sidesite="{f}_mcp_es"/><site site="{f}_hood1"/>')
                s.append(f'<geom geom="w_{f}_pip_e" sidesite="{f}_pip_es"/><site site="{f}_slip"/>')
            s.append("</spatial>")
        path = ('<site site="o_FPL"/><site site="ct_fpl"/><site site="pc_fpl"/><site site="thumb_mc_f"/>'
                '<geom geom="w_thumb_mcp_f" sidesite="thumb_mcp_fs"/><site site="thumb_pp_f"/>'
                '<geom geom="w_thumb_ip_f" sidesite="thumb_ip_fs"/><site site="thumb_ins_f"/>')
        path = self.cad_paths.get("t_FPL", path)
        s.append(f'<spatial name="t_FPL" stiffness="{k_f:.6g}" damping="5" springlength="0 1">{path}</spatial>')
        if h.se_coil_bind:
            s.append(f'<spatial name="t_FPL_cb" stiffness="{k_cb:.6g}" damping="0" springlength="0 1">{path}</spatial>')
        s.append(f'<spatial name="t_EPL" stiffness="{k_e:.6g}" damping="3" springlength="0 1">')
        if "t_EPL" in self.cad_paths:
            s.append(self.cad_paths["t_EPL"])
        else:
            s.append('<site site="o_EPL"/><site site="ret_epl"/><site site="epl_pulley"/><site site="thumb_mc_rd"/><site site="thumb_mc_e"/>')
            s.append('<geom geom="w_thumb_mcp_e" sidesite="thumb_mcp_es"/><site site="thumb_pp_e"/>')
            s.append('<geom geom="w_thumb_ip_e" sidesite="thumb_ip_es"/><site site="thumb_ins_e"/>')
        s.append("</spatial>")
        loops = [("WFX", "wrist_flex", h.r_wrist, h.k_wrist_rad), ("WDV", "wrist_dev", h.r_wdv, h.k_wrist_rad), ("PRO", "pro", h.r_pro, h.k_pro_rad), ("TAB", "thumb_cmc_abd", h.r_tab, h.k_tab_rad)]
        if getattr(self, "thumb_r5", False) and h.opp_loop:
            # OPP as the CAD has it (tendons.json opp_opponens / opp_reposition): one spool, a
            # closed loop round the 7 mm drum on the thumb metacarpal base, opponens strand
            # flexes the CMC, reposition strand extends it. No series spring.
            loops.append(("OPP", "thumb_cmc_flex", h.r_opp, h.k_opp_rad))
        else:
            s.append(f'<spatial name="t_OPP" stiffness="{k_f:.6g}" damping="5" springlength="0 1">')
            s.append('<site site="o_OPP"/><site site="opp_pulley"/><site site="thumb_opp_ins"/>')
            s.append("</spatial>")
        # Wrist, pronation and thumb: closed cable loops (bilateral, pretensioned).
        for u, j, r, kr in loops:
            k = kr / r ** 2
            s.append(f'<fixed name="t_{u}" stiffness="{k:.6g}" damping="{0.02/r**2:.6g}" springlength="0">')
            s.append(f'<joint joint="s_{u}" coef="1"/><joint joint="{j}" coef="{-r}"/>')
            s.append("</fixed>")
        s.append("</tendon>")
        return "\n".join(s)

    def actuators_xml(self):
        s = ["<actuator>"]
        for u in UNITS:
            # Force at the tendon end of the spool (N), computed by the motor model (motor.py).
            s.append(f'<motor name="m_{u}" joint="s_{u}" gear="1" ctrllimited="false"/>')
        # Elbow study motors (torque at the joint, set by plant.elbow_torque), after the units.
        for j in elbow_joints(self.h):
            s.append(f'<motor name="m_{j}" joint="{j}" gear="1" ctrllimited="false"/>')
        s.append("</actuator>")
        return "\n".join(s)

    def sensors_xml(self):
        s = ["<sensor>"]
        for u in UNITS:
            s.append(f'<jointpos name="x_{u}" joint="s_{u}"/>')
        s.append("</sensor>")
        return "\n".join(s)


def elbow_joints(h):
    return {"": [], "A": ["elbow_flex"], "B": ["elbow_flex", "humeral"]}[h.elbow_variant]


def build_xml(hand: Hand | None = None):
    b = Builder(hand)
    return b.xml(), b
