"""Checks of the CAD mesh contact geometry (meshes.py) against the CAD.

1. Hull fit: the palmar surface of the palm pad pieces (MuJoCo ray casts on the convex
   pieces) against the STL itself (ray casts on the triangles), palm frame, over the seat.
2. Seat: a ball pushed along the seat axis (palm -y at the palm_seat.json centre) into the
   palm pieces: ball centre y at first touch and the quadrants (radial, distal, ulnar,
   proximal) of the contacts within 0.3 mm, against docs/handkit/cad/checks.json
   ball_contact.seat_first_contact.
3. Rest: gravity into the palm, hand held at home with the thumb abducted out of the way
   (TAB -57 deg), a ball dropped 5 mm above the seat: where it settles after 1 s.
4. Profile: palm pad surface height map (palm frame, mm) against palm_seat.json features.

    python -m hk5.meshcheck        -> docs/handkit/sim/r5/cad_mesh.json
"""
from __future__ import annotations

import json
import math
import os

import mujoco
import numpy as np

from .params import CAD_DOCS, DOCS


def tri_hmap(tri, xs, zs):
    """Most palmar (min y) point of a triangle soup along y at each (x, z), palm frame."""
    A, B, C = tri[:, 0, [0, 2]], tri[:, 1, [0, 2]], tri[:, 2, [0, 2]]
    lo = np.minimum(np.minimum(A, B), C)
    hi = np.maximum(np.maximum(A, B), C)
    H = np.full((len(zs), len(xs)), np.nan)
    for j, z in enumerate(zs):
        sel = (lo[:, 1] <= z) & (hi[:, 1] >= z)
        t, a, b, c, l2, h2 = tri[sel], A[sel], B[sel], C[sel], lo[sel], hi[sel]
        for i, x in enumerate(xs):
            s2 = (l2[:, 0] <= x) & (h2[:, 0] >= x)
            if not s2.any():
                continue
            aa, bb, cc, tt = a[s2], b[s2], c[s2], t[s2]
            v0, v1, v2 = bb - aa, cc - aa, np.array([x, z]) - aa
            den = v0[:, 0] * v1[:, 1] - v1[:, 0] * v0[:, 1]
            ok = np.abs(den) > 1e-14
            dd = np.where(ok, den, 1.0)
            u = (v2[:, 0] * v1[:, 1] - v1[:, 0] * v2[:, 1]) / dd
            w = (v0[:, 0] * v2[:, 1] - v2[:, 0] * v0[:, 1]) / dd
            ins = ok & (u >= -1e-9) & (w >= -1e-9) & (u + w <= 1 + 1e-9)
            if ins.any():
                y = (1 - u - w) * tt[:, 0, 1] + u * tt[:, 1, 1] + w * tt[:, 2, 1]
                H[j, i] = y[ins].min()
    return H


def main():
    from .meshes import triangles_in_link
    from .plant import Plant
    p = Plant()
    m, d = p.m, p.d
    st = json.load(open(os.path.join(CAD_DOCS, "palm_seat.json")))
    chk = json.load(open(os.path.join(CAD_DOCS, "checks.json")))["ball_contact"]
    out = {"note": __doc__.strip().splitlines()[0], "geoms": {}}
    names = [m.geom(g).name for g in p.hand_geoms]
    for pre in ("pad_palm", "palm_shell", "palm_carpus", "thumb_thenar", "index_", "forearm", "elbow"):
        out["geoms"][pre] = sum(1 for n in names if n.startswith(pre))
    out["geoms"]["hand_total"] = len(names)
    mujoco.mj_forward(m, d)
    Rp = d.xmat[p.palm_body].reshape(3, 3).copy()
    op = d.xpos[p.palm_body].copy()
    palm_geoms = [g for g in p.hand_geoms if m.geom_bodyid[g] == p.palm_body]
    pad_geoms = [g for g in palm_geoms if m.geom(g).name.startswith("pad_palm")]

    # 1. hull fit on the pad: rays along +y (palm) from y = -80 mm.
    tri = triangles_in_link("palm_pad") * 1000.0
    xs = np.arange(-50.0, 30.01, 2.0)
    zs = np.arange(4.0, 78.01, 2.0)
    Hm = tri_hmap(tri, xs, zs)
    Hh = np.full_like(Hm, np.nan)
    gid = np.zeros(1, np.int32)
    mask = np.zeros(m.ngeom, np.uint8)
    geomgroup = None
    # mj_ray over every geom, keep hits on pad pieces only
    pad_set = set(pad_geoms)
    for j, z in enumerate(zs):
        for i, x in enumerate(xs):
            p0 = op + Rp @ (np.array([x, -80.0, z]) / 1000.0)
            dv = Rp @ np.array([0.0, 1.0, 0.0])
            # cast repeatedly skipping non-pad hits by using bodyexclude = -1 and a geomgroup
            dist = mujoco.mj_ray(m, d, p0, dv, geomgroup, 1, -1, gid)
            tries = 0
            while dist >= 0 and gid[0] not in pad_set and tries < 6:
                p0 = p0 + dv * (dist + 1e-5)
                dist = mujoco.mj_ray(m, d, p0, dv, geomgroup, 1, -1, gid)
                tries += 1
            if dist >= 0 and gid[0] in pad_set:
                hit = Rp.T @ (p0 + dv * dist - op) * 1000.0
                Hh[j, i] = hit[1]
    cx, cz = st["centre_mm"][0], st["centre_mm"][2]
    rho = np.hypot(xs[None, :] - cx, zs[:, None] - cz)
    both = ~np.isnan(Hm) & ~np.isnan(Hh)
    diff = Hh - Hm  # hull more palmar (overfill) = negative
    def stats(sel):
        s = both & sel
        if not s.any():
            return None
        return {"points": int(s.sum()), "overfill_max_mm": round(float(-diff[s].min()), 3), "overfill_mean_mm": round(float(-diff[s].mean()), 3),
                "underfill_max_mm": round(float(diff[s].max()), 3)}
    out["hull_fit_palm_pad"] = {"seat_rho_lt_30mm": stats(rho < 30), "whole_pad": stats(np.ones_like(rho, bool))}

    # 4. profile against palm_seat.json
    def at(x, z):
        i = int(np.argmin(abs(xs - x))); j = int(np.argmin(abs(zs - z)))
        return None if np.isnan(Hm[j, i]) else round(float(Hm[j, i]), 2)
    prof = {"rim_y_mm (json)": st["rim_y_mm"], "apex_y_mm (json)": round(st["centre_mm"][1], 2), "apex_y_mm (stl)": at(cx, cz)}
    for k, e in enumerate(st.get("eminences", [])):
        c = e["centre_mm"]
        prof[f"eminence_{k}_top_y_mm (json)"] = round(st["rim_y_mm"] - e["proud_of_rim_mm"], 2)
        prof[f"eminence_{k}_top_y_mm (stl at x {c[0]}, z {c[2]})"] = at(c[0], c[2])
    lip = st["lip"]
    prof["heel_lip_top_y_mm (json)"] = round(st["rim_y_mm"] - lip["proud_mm"], 2)
    prof["heel_lip_top_y_mm (stl, min over x span at z)"] = None
    jl = int(np.argmin(abs(zs - lip["z_mm"])))
    sel = (xs >= lip["x_mm"][0]) & (xs <= lip["x_mm"][1])
    row = Hm[jl, sel]
    if np.any(~np.isnan(row)):
        prof["heel_lip_top_y_mm (stl, min over x span at z)"] = round(float(np.nanmin(row)), 2)
    # most proud point of the pad
    k = np.nanargmin(Hm)
    jj, ii = np.unravel_index(k, Hm.shape)
    prof["most_palmar_point_mm (stl)"] = [float(xs[ii]), round(float(Hm[jj, ii]), 2), float(zs[jj])]
    out["profile"] = prof
    out["height_map_palm_pad"] = {"xs_mm": xs[::2].tolist(), "zs_mm": zs[::2].tolist(), "y_mm": [[None if np.isnan(v) else round(float(v), 1) for v in r[::2]] for r in Hm[::2]]}

    # 2. seat first contact along the axis.
    bg = p.ball_geom
    ft = np.zeros(6)
    seats = []
    for D in (0.040, 0.067, 0.100):
        R = D / 2
        m.geom_size[bg][0] = R
        m.geom_rbound[bg] = R
        def place(y):
            d.qpos[p.ball_q:p.ball_q + 3] = op + Rp @ np.array([cx / 1000, y, cz / 1000])
            mujoco.mj_kinematics(m, d)
        def mind(gs):
            return min(mujoco.mj_geomDistance(m, d, bg, g, 0.01, ft) for g in gs)
        lo, hi = -0.25, 0.0
        for _ in range(40):
            mid = 0.5 * (lo + hi)
            place(mid)
            if mind(palm_geoms) > 0:
                lo = mid
            else:
                hi = mid
        place(lo)
        quad = [0, 0, 0, 0]
        pts = []
        for g in palm_geoms:
            dist = mujoco.mj_geomDistance(m, d, bg, g, 0.01, ft)
            if dist < 0.0003:
                q = Rp.T @ (ft[:3] - op) * 1000
                a = math.atan2(q[2] - cz, q[0] - cx)  # 0 radial (+x), pi/2 distal
                quad[int(((a + math.pi / 4) % (2 * math.pi)) // (math.pi / 2))] += 1
                pts.append([round(float(v), 1) for v in q])
        cad = next((c for c in chk["seat_first_contact"] if abs(c["ball_diameter_mm"] - D * 1000) < 0.5), None)
        seats.append({"ball_diameter_mm": D * 1000, "centre_y_mm (sim)": round(lo * 1000, 2), "centre_y_mm (cad check)": cad and cad["ball_centre_y_mm"],
                      "pieces_in_contact_per_quadrant [radial, distal, ulnar, proximal]": quad, "quadrants (sim)": sum(1 for q in quad if q),
                      "quadrants (cad check)": cad and cad["quadrants_in_contact"], "contact_points_mm": pts[:12]})
    out["seat_first_contact"] = seats

    # 3. rest under gravity into the palm.
    rest = []
    hand_q = [p.qadr[n] for n in p.jid if n not in ("ball",) and not n.startswith("s_")]
    for D, mass in ((0.040, 0.010), (0.067, 0.057), (0.100, 0.020)):
        mujoco.mj_resetData(m, d)
        R = D / 2
        m.geom_size[bg][0] = R
        m.geom_rbound[bg] = R
        m.body_mass[p.ball_body] = mass
        m.body_inertia[p.ball_body] = [0.4 * mass * R * R] * 3
        from . import contact
        contact.configure(p, R, mass, 0.6, 0.8, 0.4)
        q0 = d.qpos.copy()
        q0[p.qadr["thumb_cmc_abd"]] = -57 * math.pi / 180
        q0[p.qadr["thumb_cmc_flex"]] = -15 * math.pi / 180
        g0 = m.opt.gravity.copy()
        m.opt.gravity[:] = Rp @ np.array([0.0, 9.81, 0.0])  # into the palm
        d.qpos[:] = q0
        mujoco.mj_forward(m, d)
        d.qpos[p.ball_q:p.ball_q + 3] = op + Rp @ np.array([cx / 1000, -0.0183 - R - 0.005, cz / 1000])
        d.qpos[p.ball_q + 3:p.ball_q + 7] = [1, 0, 0, 0]
        for k in range(4000):
            d.qpos[hand_q] = q0[hand_q]
            d.qvel[:p.ball_v] = 0
            mujoco.mj_step(m, d)
        c = Rp.T @ (d.qpos[p.ball_q:p.ball_q + 3] - op) * 1000
        rest.append({"ball_diameter_mm": D * 1000, "rest_centre_mm": [round(float(v), 2) for v in c],
                     "offset_from_seat_axis_mm": round(float(math.hypot(c[0] - cx, c[2] - cz)), 2),
                     "speed_m_s": round(float(np.linalg.norm(d.qvel[p.ball_v:p.ball_v + 3])), 4),
                     "contacts": sorted({m.geom(g).name.rsplit("_", 1)[0] for g, *_ in p.ball_contacts()})})
        m.opt.gravity[:] = g0
    out["rest_in_seat"] = rest
    path = os.path.join(DOCS, "r5", "cad_mesh.json")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    json.dump(out, open(path, "w"), indent=1)
    print(json.dumps({k: v for k, v in out.items() if k != "height_map_palm_pad"}, indent=1))


if __name__ == "__main__":
    main()
