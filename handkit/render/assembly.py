"""HandKit assembly plan illustrations.

blender -b -P handkit/render/assembly.py -- OUT_DIR [QUALITY] [WHAT]
  OUT_DIR  docs/handkit/assembly/images
  QUALITY  final | preview
  WHAT     all | steps | exploded | plates (comma list)

One image per step of docs/handkit/assembly/steps.json (step_NN_<slug>.png): the step's parts
in colour at their exploded offsets with arrows back to their seats, the rest of the hand
ghosted. Plus exploded_view.png (whole kit) and print_plates.png (every plate of
docs/handkit/cad/plates, read from the 3MF files).
"""
import math
import os
import re
import sys
import xml.etree.ElementTree as ET
import zipfile

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hk_common as hk  # noqa: E402

A = hk.args()
OUT = A[0] if A else os.path.join(hk.ASSEMBLY_DIR, "images")
QUALITY = A[1] if len(A) > 1 else "final"
WHAT = (A[2] if len(A) > 2 else "all").split(",")
if "all" in WHAT:
    WHAT = ["steps", "exploded", "plates"]
RES = (1800, 1350) if QUALITY == "final" else (600, 450)
SPP = 64 if QUALITY == "final" else 16

PALETTE = {
    "shell": (0.10, 0.36, 0.95),
    "core": (0.98, 0.45, 0.10),
    "mech": (0.98, 0.62, 0.18),
    "pad": (0.05, 0.72, 0.62),
    "steel": (0.22, 0.24, 0.28),
    "servo": (0.55, 0.25, 0.85),
    "board": (0.10, 0.60, 0.25),
}


def slug(s):
    return re.sub(r"[^a-z0-9]+", "_", s.lower()).strip("_")[:48]


def kind_of(o):
    n = o.name
    if hk.is_pin(n):
        return "steel"
    src = o.get("src_mat", "")
    for k in ("shell", "core", "pad", "servo", "board", "steel"):
        if k in src:
            return k
    return "mech"


def technical_mats():
    mats = {}
    for k, rgb in PALETTE.items():
        m = bpy.data.materials.new("T_" + k)
        nt, b, out = hk._bsdf(m)
        hk._set(b, "Base Color", (*rgb, 1))
        hk._set(b, "Roughness", 0.45 if k != "steel" else 0.25)
        hk._set(b, "Metallic", 0.0)
        hk._set(b, "Coat Weight", 0.2)
        mats[k] = m
    g = bpy.data.materials.new("T_ghost")
    nt, b, out = hk._bsdf(g)
    hk._set(b, "Base Color", (0.62, 0.64, 0.68, 1))
    hk._set(b, "Roughness", 0.6)
    hk._set(b, "Alpha", 0.10)
    mats["ghost"] = g
    a = bpy.data.materials.new("T_arrow")
    nt, b, out = hk._bsdf(a)
    hk._set(b, "Base Color", (0.08, 0.08, 0.09, 1))
    hk._set(b, "Roughness", 0.5)
    mats["arrow"] = a
    return mats


def solid_kind_mats():
    """Assembled-look colours for the exploded view (shell dark, core grey, pad warm)."""
    return {
        "shell": hk.mat_simple("E_shell", (0.035, 0.037, 0.042), 0.5, coat=0.2),
        "core": hk.mat_simple("E_core", (0.20, 0.21, 0.23), 0.55),
        "mech": hk.mat_simple("E_mech", (0.30, 0.31, 0.33), 0.55),
        "pad": hk.mat_simple("E_pad", (0.42, 0.40, 0.37), 0.7),
        "steel": hk.mat_steel("E_steel"),
        "servo": hk.mat_simple("E_servo", (0.02, 0.02, 0.025), 0.35, coat=0.3),
        "board": hk.mat_simple("E_board", (0.02, 0.18, 0.08), 0.35, coat=0.6),
    }


def light_studio():
    sc = bpy.context.scene
    w = bpy.data.worlds.new("w")
    w.use_nodes = True
    bg = w.node_tree.nodes["Background"]
    bg.inputs[0].default_value = (1, 1, 1, 1)
    bg.inputs[1].default_value = 1.0
    sc.world = w
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
    sun.data.energy = 2.5
    sun.data.angle = math.radians(25)
    sun.rotation_euler = (math.radians(35), math.radians(-20), math.radians(30))
    sc.collection.objects.link(sun)
    hk.render_setup(RES, SPP)
    sc.view_settings.view_transform = "Standard"
    sc.view_settings.look = "None"
    sc.view_settings.exposure = 0.0
    sc.cycles.transparent_max_bounces = 64
    sc.cycles.adaptive_threshold = 0.02


def arrow(name, a, b, mat, r=0.00045):
    """Line from a (exploded position) to b (seat), cone head at b's side."""
    d = b - a
    L = d.length
    if L < 0.002:
        return []
    rot = Vector((0, 0, 1)).rotation_difference(d.normalized()).to_matrix().to_4x4()
    head = min(0.004, L * 0.3)
    out = []
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=16, radius1=r, radius2=r, depth=L - head)
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    o.matrix_world = Matrix.Translation(a + d.normalized() * (L - head) / 2) @ rot
    o.data.materials.append(mat)
    out.append(o)
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=24, radius1=r * 3.2, radius2=0.0, depth=head)
    me = bpy.data.meshes.new(name + "_h")
    bm.to_mesh(me)
    bm.free()
    h = bpy.data.objects.new(name + "_h", me)
    bpy.context.scene.collection.objects.link(h)
    h.matrix_world = Matrix.Translation(b - d.normalized() * head / 2) @ rot
    h.data.materials.append(mat)
    out.append(h)
    return out


def centroid(o):
    lo, hi = hk.bounds([o])
    return (lo + hi) / 2


def camera_fit(fit, view, margin=1.15, up=Vector((0, 0, 1)), ortho=False):
    aspect = RES[0] / RES[1]
    lens = 70
    d, c = hk.fit_distance(fit, Vector(view), lens, aspect, margin=margin, up=up)
    cam = hk.camera("cam", c + Vector(view).normalized() * d, c, lens=lens, up=up)
    return cam


def clear_helpers():
    for o in list(bpy.context.scene.objects):
        if o.type == "CAMERA" or o.name.startswith(("arrow", "label")):
            bpy.data.objects.remove(o, do_unlink=True)


def resolve(objs, name):
    """steps.json name -> objects (spool -> spool_01..16, servo N -> bought-in servo with id N)."""
    if name in objs:
        return [objs[name]]
    if name.startswith("pin ") and "pin_" + name[4:] in objs:
        return [objs["pin_" + name[4:]]]
    m = re.match(r"servo (\d+)$", name)
    if m:
        k = int(m.group(1))
        return [o for n, o in objs.items() if re.match(rf"(sc09|st3215|sts3215|scs\w*)_0*{k}$", n)]
    hits = [o for n, o in objs.items() if re.match(rf"{re.escape(name)}_\d+$", n)]
    return hits


def joint_child_parts(objs, joint):
    a = hk.assembly()
    j = next((x for x in a["joints"] if x["name"] == joint), None)
    if not j:
        return []
    lk = hk.link_of()
    return [o for n, o in objs.items() if (o.get("link") or lk.get(n)) == j["child"]]


def render_steps(objs, mats):
    steps = hk.load_json(os.path.join(hk.ASSEMBLY_DIR, "steps.json"))
    servos = [o for n, o in objs.items() if re.match(r"(sc09|st3215|sts3215|scs)", n)]
    written = []
    for st in steps["steps"]:
        clear_helpers()
        n = st["step"]
        if not st.get("exploded_offsets_mm_hand_frame") and "print" in st["title"].lower():
            continue  # the print step is illustrated by print_plates.png (copied in plates())
        offs = {}
        for e in st.get("exploded_offsets_mm_hand_frame") or []:
            for o in resolve(objs, e["name"]):
                offs[o.name] = e["offset"]
        hi = set()
        for p in st.get("parts") or []:
            for o in resolve(objs, p):
                hi.add(o.name)
        hi |= set(offs)
        if not hi:
            for j in st.get("moving_parts") or []:
                if j.startswith("servo "):
                    hi |= {o.name for o in resolve(objs, j)}
                else:
                    hi |= {o.name for o in joint_child_parts(objs, j)}
        if not hi and any(re.search(r"servo|sc09|st3215|sts3215|scs0009", (h if isinstance(h, str) else h.get("item", "") + h.get("bom", "")).lower())
                      for h in st.get("hardware") or []):
            hi = {o.name for o in servos}
        if not hi:
            hi = set(objs)
        hk.set_pose(objs, {}, offsets_mm=offs)
        for name, o in objs.items():
            o.hide_render = False
            o.data.materials.clear()
            o.data.materials.append(mats[kind_of(o)] if name in hi else mats["ghost"])
            o.visible_shadow = name in hi
        arrows = []
        for name in offs:
            if math.sqrt(sum(v * v for v in offs[name])) < 1.0:
                continue
            o = objs[name]
            c_now = centroid(o)
            c_home = c_now - Vector(offs[name]) / 1000.0
            arrows += arrow(f"arrow_{name}", c_now, c_home, mats["arrow"])
        fit = [objs[x] for x in hi]
        if offs:
            ax = Vector([sum(abs(v[i]) for v in offs.values()) for i in range(3)])
        else:
            ax = Vector((0, 0, 0))
        if ax.length < 1e-6:
            view = (0.55, 0.75, 0.42) if len(hi) < len(objs) else (0.7, -0.55, 0.45)
        elif ax.y >= max(ax.x, ax.z):
            view = (1.0, 0.35, 0.35)
        elif ax.x >= ax.z:
            view = (0.35, 1.0, 0.45)
        else:
            view = (0.75, 0.6, 0.35)
        camera_fit(fit + arrows, view, margin=1.15 if len(hi) > 1 else 1.6)
        path = os.path.join(OUT, f"step_{n:02d}_{slug(st['title'])}.png")
        hk.save_render(path)
        written.append(path)
    # Restore assembled look.
    hk.set_pose(objs, {})
    return written


def exploded(objs):
    clear_helpers()
    a = hk.assembly()
    T0 = hk.fk_home()
    lk = hk.link_of()
    E = technical_mats()
    palm_c = T0["palm"].translation + Vector((0, 0, 0.03))
    offs = {}
    for name, o in objs.items():
        o.hide_render = False
        o.visible_shadow = True
        o.data.materials.clear()
        o.data.materials.append(E[kind_of(o)])
        link = o.get("link") or lk.get(name, "forearm")
        k = kind_of(o)
        v = Vector((0, 0, 0))
        if link not in ("forearm", "wrist_cross", "palm"):
            p = T0[link].translation
            v += (p - palm_c) * 0.55
            v.z += 0.0
        if link == "palm":
            v += Vector((0, 0, 0.045))
        if link == "wrist_cross":
            v += Vector((0, 0, 0.022))
        if k == "shell" and link != "forearm":
            v += Vector((0, 0.010, 0))
        if k == "pad":
            v += Vector((0, -0.012, 0))
        if name == "palm_cover":
            v += Vector((0, 0.03, 0))
        if name == "palm_pad":
            v += Vector((0, -0.03, 0))
        if link == "forearm":
            if "cover_dorsal" in name:
                v += Vector((0, 0.07, 0))
            elif "cover_palmar" in name:
                v += Vector((0, -0.08, 0))
            elif k in ("servo",) or name.startswith("spool"):
                c = centroid(o)
                v += Vector((0.035 if c.x > 0 else -0.035, 0, 0))
            elif "board" in name:
                v += Vector((0, -0.12, 0))
            elif "stop_bar" in name:
                c = centroid(o)
                v += Vector((0.06 if c.x > 0 else -0.06, 0, 0))
        offs[name] = tuple(x * 1000 for x in v)
    hk.set_pose(objs, {}, offsets_mm=offs)
    camera_fit(list(objs.values()), (0.55, 0.75, 0.35), margin=1.04, up=Vector((0.8, -0.6, 0.0)))
    path = os.path.join(OUT, "exploded_view.png")
    hk.save_render(path)
    hk.set_pose(objs, {})
    return path


def read_3mf(path):
    """Returns [(name, verts Nx3 (mm), tris Mx3)] placed by the build items."""
    with zipfile.ZipFile(path) as z:
        xml = z.read("3D/3dmodel.model")
    ns = {"m": "http://schemas.microsoft.com/3dmanufacturing/core/2015/02"}
    root = ET.fromstring(xml)
    objs = {}
    for ob in root.find("m:resources", ns).findall("m:object", ns):
        mesh = ob.find("m:mesh", ns)
        if mesh is None:
            continue
        vs = np.array([[float(v.get("x")), float(v.get("y")), float(v.get("z"))]
                       for v in mesh.find("m:vertices", ns)], dtype=np.float32)
        ts = np.array([[int(t.get("v1")), int(t.get("v2")), int(t.get("v3"))]
                       for t in mesh.find("m:triangles", ns)], dtype=np.int32)
        objs[ob.get("id")] = (ob.get("name"), vs, ts)
    out = []
    for it in root.find("m:build", ns).findall("m:item", ns):
        name, vs, ts = objs[it.get("objectid")]
        tr = it.get("transform")
        if tr:
            m = [float(x) for x in tr.split()]
            R = np.array([[m[0], m[3], m[6]], [m[1], m[4], m[7]], [m[2], m[5], m[8]]])
            t = np.array(m[9:12])
            vs = vs @ R.T + t
        out.append((name, vs, ts))
    return out


def mesh_from(name, vs, ts):
    me = bpy.data.meshes.new(name)
    me.vertices.add(len(vs))
    me.vertices.foreach_set("co", (vs / 1000.0).astype(np.float32).ravel())
    me.loops.add(len(ts) * 3)
    me.loops.foreach_set("vertex_index", ts.ravel())
    me.polygons.add(len(ts))
    me.polygons.foreach_set("loop_start", np.arange(0, len(ts) * 3, 3, dtype=np.int32))
    me.update()
    me.validate()
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    me.shade_smooth()
    return o


def text(name, s, loc, size, mat):
    cu = bpy.data.curves.new(name, "FONT")
    cu.body = s
    cu.size = size
    cu.align_x = "LEFT"
    o = bpy.data.objects.new("label_" + name, cu)
    bpy.context.scene.collection.objects.link(o)
    o.location = loc
    o.data.materials.append(mat)
    return o


def plates():
    hk.reset()
    light_studio()
    sc = bpy.context.scene
    pdir = os.path.join(hk.CAD, "plates")
    files = sorted(f for f in os.listdir(pdir) if f.endswith(".3mf") and not f.endswith(".gcode.3mf"))
    bed = hk.mat_simple("P_bed", (0.55, 0.56, 0.58), 0.8)
    petg = hk.mat_simple("P_petg", (0.05, 0.052, 0.058), 0.45, coat=0.2)
    tpu = hk.mat_simple("P_tpu", (0.42, 0.40, 0.37), 0.7)
    ink = hk.mat_simple("P_ink", (0.08, 0.08, 0.09), 0.6)
    cols = 3
    gap = 0.30
    allobj = []
    for i, f in enumerate(files):
        ox = (i % cols) * gap
        oy = -(i // cols) * gap
        bpy.ops.mesh.primitive_cube_add(size=1.0)
        b = bpy.context.active_object
        b.name = f"bed_{i}"
        b.scale = (0.256, 0.256, 0.004)
        b.location = (ox + 0.128, oy + 0.128, -0.002)
        b.data.materials.append(bed)
        allobj.append(b)
        m = tpu if "tpu" in f else petg
        for name, vs, ts in read_3mf(os.path.join(pdir, f)):
            o = mesh_from(f"{f}_{name}", vs, ts)
            o.location = (ox, oy, 0)
            o.data.materials.append(m)
            allobj.append(o)
        label = f.replace(".3mf", "").replace("_", " ")
        allobj.append(text(f"t{i}", label, Vector((ox, oy - 0.028, 0)), 0.016, ink))
    bpy.context.view_layer.update()
    beds = [o for o in allobj if o.name.startswith("bed_")]
    cam = camera_fit(beds, (0.0, -0.32, 1.0), margin=1.10, up=Vector((0, 1, 0)))
    path = os.path.join(OUT, "print_plates.png")
    hk.save_render(path)
    steps = hk.load_json(os.path.join(hk.ASSEMBLY_DIR, "steps.json"))
    for st in steps["steps"]:
        if not st.get("exploded_offsets_mm_hand_frame") and "print" in st["title"].lower():
            import shutil
            shutil.copyfile(path, os.path.join(OUT, f"step_{st['step']:02d}_{slug(st['title'])}.png"))
    return path


os.makedirs(OUT, exist_ok=True)
if "steps" in WHAT or "exploded" in WHAT:
    hk.reset()
    objs = hk.import_hand()
    for n, o in objs.items():
        o["src_mat"] = o.active_material.name.lower() if o.active_material else ""
    hk.add_pins(objs)
    hk.smooth_normals(objs)
    light_studio()
    mats = technical_mats()
    if "steps" in WHAT:
        render_steps(objs, mats)
    if "exploded" in WHAT:
        exploded(objs)
if "plates" in WHAT:
    plates()
print("DONE", flush=True)
