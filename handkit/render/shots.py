"""HandKit product stills.

blender -b -P handkit/render/shots.py -- SHOTS QUALITY OUT_DIR
  SHOTS   comma list of hero,palm,power_grasp,pinch,voronoi,fingertip,hand_dark (or all)
  QUALITY final (full size, high samples) | preview (quarter size, low samples)
"""
import math
import os
import sys
import time

import bpy
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hk_common as hk  # noqa: E402

A = hk.args()
SHOTS = (A[0] if A else "all").split(",")
QUALITY = A[1] if len(A) > 1 else "final"
OUT = A[2] if len(A) > 2 else hk.DOCS_RENDER
ALL = ["hero", "palm", "power_grasp", "pinch", "voronoi", "fingertip", "hand_dark"]
if SHOTS == ["all"]:
    SHOTS = ALL

WIDE = (3840, 2160)
SQUARE = (2160, 2160)


def res(r):
    return (r[0] // 4, r[1] // 4) if QUALITY == "preview" else r


def spp(n):
    return max(24, n // 8) if QUALITY == "preview" else n


def build():
    hk.reset()
    objs = hk.import_hand()
    hk.add_pins(objs)
    hk.smooth_normals(objs)
    mats = hk.apply_materials(objs)
    return objs, mats


def bvh_of(objs, names):
    verts, polys = [], []
    for n in names:
        o = objs[n]
        mw = o.matrix_world
        me = o.data
        off = len(verts)
        verts += [mw @ v.co for v in me.vertices]
        polys += [[off + i for i in p.vertices] for p in me.polygons]
    return BVHTree.FromPolygons(verts, polys)


def hand_parts(objs):
    return [n for n, o in objs.items() if not hk.is_forearm(n, o) and not hk.is_pin(n)]


def close_on_ball(objs, radius):
    """Power grasp on a ball: fingers and thumb flex until they touch it, like a real hand.

    The ball sits against the palm pad below the knuckles. Each digit closes MCP and PIP
    together until one of its links reaches the ball surface, then closes PIP alone.
    Distances use each link's home-pose BVH and the ball centre taken into the link frame.
    """
    q = {"wrist_flex": 8, "thumb_cmc_abd": 40, "index_abd": -3, "ring_abd": 3, "little_abd": 6}
    hk.set_pose(objs, {})
    T0 = hk.fk_home()
    lk = hk.link_of()
    # Ball against the palm pad.
    pad = bvh_of(objs, ["palm_pad"])
    hit = pad.ray_cast(Vector((0.004, -0.2, 0.052)), Vector((0, 1, 0)))
    centre = hit[0] + Vector((0, -(radius + 0.0005), 0.0))
    # Home BVH per link.
    by_link = {}
    for n, o in objs.items():
        if hk.is_pin(n) or hk.is_forearm(n, o):
            continue
        by_link.setdefault(o.get("link") or lk.get(n), []).append(n)
    trees = {l: bvh_of(objs, ns) for l, ns in by_link.items()}

    def touching(qq, links):
        T = hk.fk(qq)
        for l in links:
            D = T[l] @ T0[l].inverted()
            c = D.inverted() @ centre
            h = trees[l].find_nearest(c, radius + 0.0004)
            if h[0] is not None:
                return True
        return False

    digits = {
        "index": ("index_mcp", "index_pip", ["index_proximal", "index_middle", "index_distal"]),
        "middle": ("middle_mcp", "middle_pip", ["middle_proximal", "middle_middle", "middle_distal"]),
        "ring": ("ring_mcp", "ring_pip", ["ring_proximal", "ring_middle", "ring_distal"]),
        "little": ("little_mcp", "little_pip", ["little_proximal", "little_middle", "little_distal"]),
        "thumb": ("thumb_mcp", "thumb_ip", ["thumb_metacarpal", "thumb_proximal", "thumb_distal"]),
    }
    for d, (j1, j2, links) in digits.items():
        if d == "thumb":
            for k in range(0, 101):
                qq = dict(q)
                qq["thumb_cmc_flex"] = 0.5 * k
                qq[j1] = 0.4 * k
                if touching(qq, links[1:]):
                    break
                q.update(qq)
            for k in range(0, 101):
                qq = dict(q)
                qq[j2] = q.get(j2, 0) + 0.8
                if touching(qq, links[1:]) or qq[j2] > 80:
                    break
                q.update(qq)
            continue
        for k in range(0, 101):
            qq = dict(q)
            qq[j1] = 0.9 * k
            qq[j2] = 0.6 * k
            if touching(qq, links):
                break
            q.update(qq)
        for k in range(0, 120):
            qq = dict(q)
            qq[j2] = q.get(j2, 0) + 1.0
            if touching(qq, links[1:]) or qq[j2] > 105:
                break
            q.update(qq)
    print("ball grasp pose", {k: round(v, 1) for k, v in q.items()}, flush=True)
    hk.set_pose(objs, q)
    return q, centre


def pinch_pose(objs, diameter):
    """Opposition pose from checks.json (pads touching), opened until the gap equals diameter."""
    ck = hk.load_json(os.path.join(hk.CAD, "checks.json"))
    base = next(x["pose_deg"] for x in ck["thumb_opposition"] if x["finger"] == "index")
    q0 = dict(hk.pose_named("relaxed"))
    q0.update({"middle_mcp": 40, "middle_pip": 55, "ring_mcp": 50, "ring_pip": 65,
               "little_mcp": 58, "little_pip": 72, "wrist_flex": -8})
    q0.update(base)
    best = None
    # Open every flexion joint of the pair by the same fraction of its contact angle until the
    # pad gap equals the object (the CAD's contact pose changes from build to build).
    opening = ("index_mcp", "index_pip", "thumb_mcp", "thumb_ip")
    for k in range(0, 101):
        u = k / 100.0
        q = dict(q0)
        for jn in opening:
            q[jn] = base[jn] * (1.0 - 0.9 * u)
        hk.set_pose(objs, q)
        ti = bvh_of(objs, ["thumb_distal_pad"])
        ii = objs["index_distal_pad"]
        mw = ii.matrix_world
        gap = 1e9
        pair = None
        for v in list(ii.data.vertices)[::7]:
            p = mw @ v.co
            h = ti.find_nearest(p)
            if h[0] is not None and h[3] < gap:
                gap, pair = h[3], (p, h[0])
        if best is None or gap > best[2]:
            best = (q, pair, gap)
        if gap >= diameter:
            best = (q, pair, gap)
            break
    q, pair, gap = best
    hk.set_pose(objs, q)
    centre = (pair[0] + pair[1]) / 2
    print("pinch gap", gap, flush=True)
    return q, centre


def setup_view(fit, view, up, lens, aspect, margin=1.1, shift=(0.0, 0.0), fstop=4.0, focus=None,
               dark=False, key_side=-1.0, kw=None, dist=None, centre=None):
    """Camera fitted on `fit`, shifted in frame units, plus lights and a backdrop scaled to it."""
    view = Vector(view).normalized()
    d, c = hk.fit_distance(fit, view, lens, aspect, margin=margin, up=up, center=centre)
    if dist:
        d = dist
    right, upv, fwd = hk.basis_from_view(view, up)
    fw = d * 36.0 / lens  # frame width at the subject
    fh = fw / aspect
    tgt = c - right * shift[0] * fw - upv * shift[1] * fh
    loc = tgt + view * d
    fd = (loc - (focus if focus is not None else c)).dot(view)
    hk.camera("cam", loc, tgt, lens=lens, fstop=fstop, focus=fd, up=up)
    scale = max(0.25, d * 0.55)
    kw = kw or {}
    hk.studio_lights(c, view, scale=scale, up=up, key_side=key_side, **kw)
    back = 0.6 * d
    size = (d + back) * 36.0 / lens * 1.9
    if dark:
        hk.backdrop(tgt + upv * 0.15 * fh - right * 0.1 * fw, view, back, size,
                    (0.032, 0.032, 0.035), (0.0015, 0.0015, 0.002))
        hk.world_dim(0.01)
    else:
        hk.backdrop(tgt + upv * 0.2 * fh - right * 0.15 * fw, view, back, size,
                    (0.26, 0.255, 0.25), (0.035, 0.035, 0.038))
        hk.world_dim(0.03)
    return c


def shoot(name, objs, mats):
    t0 = time.time()
    for o in list(bpy.context.scene.objects):
        if o.type in ("LIGHT", "CAMERA") or o.name.startswith(("backdrop", "prop")):
            bpy.data.objects.remove(o, do_unlink=True)
    for o in objs.values():
        o.hide_render = False
    Z = Vector((0, 0, 1))
    hand = [objs[n] for n in hand_parts(objs)]
    if name == "hero":
        hk.set_pose(objs, hk.pose_named("relaxed"))
        hk.render_setup(res(WIDE), spp(768))
        up = Vector((0.78, 0.0, 0.62)).normalized()
        knuckles = hk.bounds([objs["middle_knuckle"]])
        kc = (knuckles[0] + knuckles[1]) / 2
        setup_view(hand, (0.42, 0.85, 0.32), up, 85, 16 / 9, margin=1.08, shift=(0.02, 0.0),
                   fstop=2.8, focus=kc)
    elif name == "hand_dark":
        hk.set_pose(objs, hk.pose_named("relaxed"))
        hk.render_setup(res(WIDE), spp(768))
        # The wrist_flex pin goes through the forearm fork: without the forearm its ends would
        # stick out in the air, so it leaves with the forearm.
        fork = {"pin_" + j["name"] for j in hk.assembly()["joints"] if j["parent"] == "forearm"}
        for n, o in objs.items():
            if hk.is_forearm(n, o) or n in fork:
                o.hide_render = True
        up = Vector((-0.9, 0.0, 0.44)).normalized()
        knuckles = hk.bounds([objs["middle_knuckle"]])
        kc = (knuckles[0] + knuckles[1]) / 2
        setup_view(hand, (0.30, 0.88, 0.36), up, 85, 16 / 9, margin=1.02, shift=(0.03, 0.0), fstop=3.5, focus=kc,
                   dark=True, kw=dict(rim=2.0, fill=0.5, key=1.3))
    elif name == "palm":
        hk.set_pose(objs, hk.pose_named("open"))
        hk.render_setup(res(SQUARE), spp(640))
        setup_view(hand, (-0.25, -0.92, 0.2), Z, 85, 1.0, margin=1.12, shift=(0, -0.02), fstop=5.6,
                   key_side=1.0)
    elif name == "power_grasp":
        hk.render_setup(res(SQUARE), spp(640))
        q, cball = close_on_ball(objs, 0.0335)
        b = hk.ball("prop_tennis", 0.0335, hk.mat_tennis(), hk.mat_simple("prop_seam", (0.85, 0.85, 0.8), 0.6))
        b.location = cball
        b.rotation_euler = (0.4, 0.9, 0.2)
        setup_view(hand + [b], (0.55, -0.78, 0.30), Z, 85, 1.0, margin=1.08, fstop=5.0, focus=cball)
    elif name == "pinch":
        q, centre = pinch_pose(objs, 0.022)
        hk.render_setup(res(SQUARE), spp(640))
        s = hk.ball("prop_sphere", 0.011, hk.mat_simple("prop_ceramic", (0.80, 0.78, 0.74), 0.32, coat=0.5))
        s.location = centre
        tips = [objs[n] for n in ("index_distal_pad", "thumb_distal_pad", "index_middle_shell",
                                  "thumb_proximal_shell", "index_distal_shell", "thumb_distal_shell")]
        setup_view(tips + [s], (0.92, -0.12, 0.28), Z, 100, 1.0, margin=1.3, fstop=3.5, focus=centre)
    elif name == "voronoi":
        hk.set_pose(objs, hk.pose_named("relaxed"))
        hk.render_setup(res(SQUARE), spp(768))
        fit = [objs[n] for n in ("index_proximal_shell", "middle_proximal_shell", "ring_proximal_shell",
                                 "palm_cover")]
        lo, hi = hk.bounds([objs["middle_proximal_shell"]])
        setup_view(fit, (0.12, 0.92, 0.45), Z, 100, 1.0, margin=0.75, fstop=4.0, focus=(lo + hi) / 2,
                   kw=dict(key=1.2, rim=1.4))
    elif name == "fingertip":
        hk.set_pose(objs, hk.pose_named("relaxed"))
        hk.render_setup(res(SQUARE), spp(768))
        fit = [objs[n] for n in ("index_distal_pad", "index_distal_shell", "index_middle_shell")]
        lo, hi = hk.bounds([objs["index_distal_pad"]])
        setup_view(fit, (0.85, -0.3, 0.45), Z, 100, 1.0, margin=1.25, fstop=4.0, focus=(lo + hi) / 2,
                   kw=dict(key=1.1, rim=1.4))
    else:
        raise SystemExit("unknown shot " + name)
    # Geometry checks before any sample is spent: nothing floats, every pin sits in its joint.
    scene_meshes = [o for o in bpy.context.scene.objects if o.type == "MESH" and not o.name.startswith("backdrop")]
    hk.check_contacts(scene_meshes, label=name)
    hk.check_pins(objs, label=name)
    path = os.path.join(OUT, f"handkit_{name}.png" if QUALITY == "final" else f"preview_{name}.png")
    hk.save_render(path)
    print(f"TIME {name} {time.time() - t0:.1f}s", flush=True)


objs, mats = build()
failed = []
for s in SHOTS:
    try:
        shoot(s, objs, mats)
    except hk.CheckFailed as e:
        print(f"CHECK FAILED {s}: {e}", flush=True)
        failed.append(s)
if failed:
    print("CHECK FAILED shots: " + ", ".join(failed), flush=True)
    sys.stdout.flush()
    os._exit(1)
