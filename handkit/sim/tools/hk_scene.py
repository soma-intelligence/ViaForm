"""Shared helpers for the HandKit Blender render tools (render_episode.py, render_cad_compare.py).

The pure Python part (paths, poses, quaternions, assembly reading) works without Blender, so
the test pose and dummy episode builders run with plain python3. The scene part needs bpy.

Geometry is the real CAD: docs/handkit/sim/cad_model/visual/<part>.stl, decimated parts in
their link frame, metres (written by cad_sync.py). Bought-in parts (servos, carrier board) are
not in visual/; render_cad_compare.py extracts them from the CAD export once into
docs/handkit/sim/cad_compare/bought_in/ and the renders pick them up from there.
"""
import json
import math
import os

try:
    import bpy
    from mathutils import Matrix, Quaternion, Vector
except ImportError:  # plain python3: only the pose helpers are used
    bpy = None

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
CAD_DIR = os.path.join(REPO, "docs", "handkit", "cad")
ASSEMBLY = os.path.join(CAD_DIR, "assembly.json")
VISUAL_DIR = os.path.join(REPO, "docs", "handkit", "sim", "cad_model", "visual")
MANIFEST = os.path.join(REPO, "docs", "handkit", "sim", "cad_model", "manifest.json")
COMPARE_DIR = os.path.join(REPO, "docs", "handkit", "sim", "cad_compare")
BOUGHT_IN_DIR = os.path.join(COMPARE_DIR, "bought_in")

# Parts whose occurrences[].link_to_hand is the part's own sub-frame, not the link frame.
SUB_FRAME_PARTS = {"horn_arm_w1", "horn_arm_w2", "spool_sc09", "spool_sts3215",
                   "spool_sts3215_hub", "spool_sts3215_drum"}


# ---------------------------------------------------------------- pure python pose helpers

def load_json(path):
    with open(path) as f:
        return json.load(f)


def quat_from_matrix(r):
    """Rotation matrix (3x3 nested lists) to [w, x, y, z], w >= 0."""
    m00, m01, m02 = r[0]
    m10, m11, m12 = r[1]
    m20, m21, m22 = r[2]
    tr = m00 + m11 + m22
    if tr > 0:
        s = math.sqrt(tr + 1.0) * 2
        q = [0.25 * s, (m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s]
    elif m00 > m11 and m00 > m22:
        s = math.sqrt(1.0 + m00 - m11 - m22) * 2
        q = [(m21 - m12) / s, 0.25 * s, (m01 + m10) / s, (m02 + m20) / s]
    elif m11 > m22:
        s = math.sqrt(1.0 + m11 - m00 - m22) * 2
        q = [(m02 - m20) / s, (m01 + m10) / s, 0.25 * s, (m12 + m21) / s]
    else:
        s = math.sqrt(1.0 + m22 - m00 - m11) * 2
        q = [(m10 - m01) / s, (m02 + m20) / s, (m12 + m21) / s, 0.25 * s]
    n = math.sqrt(sum(c * c for c in q))
    q = [c / n for c in q]
    return [-c for c in q] if q[0] < 0 else q


def quat_mul(a, b):
    aw, ax, ay, az = a
    bw, bx, by, bz = b
    return [aw * bw - ax * bx - ay * by - az * bz,
            aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw]


def quat_rotate(q, v):
    p = quat_mul(quat_mul(q, [0.0, *v]), [q[0], -q[1], -q[2], -q[3]])
    return p[1:]


def quat_slerp(a, b, t):
    d = sum(x * y for x, y in zip(a, b))
    if d < 0:
        b, d = [-c for c in b], -d
    if d > 0.9995:
        q = [x + t * (y - x) for x, y in zip(a, b)]
    else:
        th = math.acos(d)
        s = math.sin(th)
        q = [(math.sin((1 - t) * th) * x + math.sin(t * th) * y) / s for x, y in zip(a, b)]
    n = math.sqrt(sum(c * c for c in q))
    return [c / n for c in q]


def pose_compose(a, b):
    """a, b: [x, y, z, qw, qx, qy, qz]; returns a * b."""
    p = quat_rotate(a[3:], b[:3])
    return [a[0] + p[0], a[1] + p[1], a[2] + p[2], *quat_mul(a[3:], b[3:])]


def pose_lerp(a, b, t):
    return [x + t * (y - x) for x, y in zip(a[:3], b[:3])] + quat_slerp(a[3:], b[3:], t)


def assembly_link_poses(pose):
    """Link frame poses in the hand frame (metres, [x,y,z,qw,qx,qy,qz]) for a CAD pose.

    home: links[].frame_at_home_hand_m. Other poses: occurrences of that pose whose part
    sits in its link frame (sub-frame parts such as spools and horn arms are skipped);
    link_to_hand is row-major 3x4 in mm. All such occurrences of one link must agree.
    """
    a = load_json(ASSEMBLY)
    names = [l["name"] for l in a["links"]]
    if pose == "home":
        out = {}
        for l in a["links"]:
            f = l["frame_at_home_hand_m"]
            out[l["name"]] = list(f["origin"]) + quat_from_matrix(f["rotation"])
        return names, out, 0.0
    out, worst = {}, 0.0
    for o in a["occurrences"]:
        if o["pose"] != pose or o["part"] in SUB_FRAME_PARTS:
            continue
        m = o["link_to_hand"]
        rot = [m[0:3], m[4:7], m[8:11]]
        p = [m[3] * 1e-3, m[7] * 1e-3, m[11] * 1e-3] + quat_from_matrix(rot)
        prev = out.get(o["link"])
        if prev is None:
            out[o["link"]] = p
        else:
            dq = abs(abs(sum(x * y for x, y in zip(prev[3:], p[3:]))) - 1.0)
            dp = max(abs(x - y) for x, y in zip(prev[:3], p[:3]))
            worst = max(worst, dp, dq)
    missing = [n for n in names if n not in out]
    if missing:
        raise SystemExit(f"pose {pose}: no link-frame occurrence for {missing}")
    return names, out, worst


def joint_order():
    return [j["name"] for j in load_json(ASSEMBLY)["joints"]]


def part_table():
    """part name -> dict(link, material, look) from the cad_sync manifest."""
    m = load_json(MANIFEST)["parts"]
    return {k: {"link": v["link"], "material": v["material"], "look": v.get("look", "")} for k, v in m.items()}


def part_style(part, material="PETG", look=""):
    """Render style key for a part name (visual STL stem or CAD export object name)."""
    base = part
    if base.startswith(("spool_sts3215_", "spool_sc09_")):
        base = base.rsplit("_", 1)[0]
    if base == "carrier_board":
        return "board"
    if base.startswith(("sts3215_", "sc09_", "st3215_")):
        return "servo"
    if base.startswith("forearm_cover_"):
        return "cover"
    if "TPU" in material or base.endswith("_pad"):
        return "tpu"
    if look in ("Core", "Mech") or base.endswith("_core") or base.startswith(("spool_", "horn_arm", "stop_bar", "wrist_cross", "forearm_spine", "palm_chassis")):
        return "petg_core"
    return "petg"


# ---------------------------------------------------------------- Blender scene helpers

# RGB in scene linear. PETG light warm grey (shells a touch lighter than cores so the parts
# read apart), TPU pads dark grey, forearm covers in the CAD look (dark PETG shell).
PALETTE = {
    "petg": ((0.62, 0.58, 0.52), 0.55, 0.0),
    "petg_core": ((0.48, 0.45, 0.40), 0.55, 0.0),
    "tpu": ((0.055, 0.057, 0.062), 0.85, 0.0),
    "cover": ((0.030, 0.032, 0.036), 0.45, 0.0),
    "servo": ((0.012, 0.012, 0.014), 0.35, 0.0),
    "board": ((0.02, 0.12, 0.05), 0.4, 0.0),
    "tennis": ((0.62, 0.78, 0.06), 1.0, 0.0),
    "tennis_seam": ((0.85, 0.85, 0.82), 0.9, 0.0),
    "foam": ((0.95, 0.30, 0.06), 0.9, 0.0),
    "aluminium": ((0.62, 0.63, 0.65), 0.35, 0.85),
    "steel": ((0.45, 0.46, 0.48), 0.3, 1.0),
    "wood": ((0.42, 0.26, 0.13), 0.7, 0.0),
    "black": ((0.02, 0.02, 0.022), 0.5, 0.0),
    "floor": ((0.55, 0.55, 0.54), 0.9, 0.0),
    "caption": ((0.06, 0.06, 0.07), 1.0, 0.0),
}
_MATS = {}


def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    _MATS.clear()
    return bpy.context.scene


def material(key):
    if key in _MATS:
        return _MATS[key]
    rgb, rough, metal = PALETTE.get(key, PALETTE["petg"])
    m = bpy.data.materials.new(key)
    m.diffuse_color = (*rgb, 1.0)
    m.roughness = rough
    m.metallic = metal
    m.use_nodes = True
    bsdf = m.node_tree.nodes.get("Principled BSDF")
    if bsdf is not None:
        bsdf.inputs["Base Color"].default_value = (*rgb, 1.0)
        bsdf.inputs["Roughness"].default_value = rough
        bsdf.inputs["Metallic"].default_value = metal
        if key == "tennis" and "Sheen Weight" in bsdf.inputs:
            bsdf.inputs["Sheen Weight"].default_value = 0.6
    if key == "caption":
        nt = m.node_tree
        nt.nodes.clear()
        em = nt.nodes.new("ShaderNodeEmission")
        em.inputs["Color"].default_value = (*rgb, 1.0)
        out = nt.nodes.new("ShaderNodeOutputMaterial")
        nt.links.new(em.outputs[0], out.inputs[0])
    _MATS[key] = m
    return m


def set_material(obj, key):
    obj.data.materials.clear()
    obj.data.materials.append(material(key))


def mat7(p):
    return Matrix.Translation(Vector(p[:3])) @ Quaternion((p[3], p[4], p[5], p[6])).to_matrix().to_4x4()


def import_stl(path):
    before = set(bpy.data.objects)
    bpy.ops.wm.stl_import(filepath=path, forward_axis="Y", up_axis="Z", global_scale=1.0)
    new = [o for o in bpy.data.objects if o not in before]
    for o in new:
        for p in o.data.polygons:
            p.use_smooth = False
    return new


def move_to(obj, coll):
    for c in list(obj.users_collection):
        c.objects.unlink(obj)
    coll.objects.link(obj)


def build_link_rigs(link_names, coll, with_bought_in=True):
    """One empty per link (named link:<name>) with that link's visual STLs as children.

    Returns ({link: empty}, skipped_links, loaded_parts). Links without parts are skipped.
    """
    parts = part_table()
    by_link = {}
    for part, info in parts.items():
        by_link.setdefault(info["link"], []).append((part, info))
    bought = []
    meta = os.path.join(BOUGHT_IN_DIR, "bought_in.json")
    if with_bought_in and os.path.exists(meta):
        for name, info in load_json(meta)["objects"].items():
            bought.append((name, info))
    rigs, skipped, loaded = {}, [], 0
    for ln in link_names:
        items = [(p, i, os.path.join(VISUAL_DIR, p + ".stl")) for p, i in sorted(by_link.get(ln, []))]
        items += [(n, i, os.path.join(BOUGHT_IN_DIR, n + ".stl")) for n, i in bought if i["link"] == ln]
        items = [it for it in items if os.path.exists(it[2])]
        if not items:
            skipped.append(ln)
            continue
        e = bpy.data.objects.new("link:" + ln, None)
        e.empty_display_size = 0.01
        coll.objects.link(e)
        for part, info, path in items:
            for o in import_stl(path):
                o.name = "sim:" + part
                move_to(o, coll)
                set_material(o, info.get("style") or part_style(part, info.get("material", ""), info.get("look", "")))
                o.parent = e
                o.matrix_parent_inverse = Matrix.Identity(4)
                loaded += 1
        rigs[ln] = e
    return rigs, skipped, loaded


def look_at(cam, eye, target):
    cam.location = Vector(eye)
    cam.rotation_mode = "QUATERNION"
    cam.rotation_quaternion = (Vector(target) - Vector(eye)).to_track_quat("-Z", "Y")


def camera_basis(direction, right_hint=None):
    """Camera right, up, back vectors for a view from `direction` (target to eye)."""
    d = Vector(direction).normalized()
    if right_hint is None:
        right = (-d).cross(Vector((0, 0, 1)))
    else:
        rh = Vector(right_hint)
        right = rh - d * rh.dot(d)
    if right.length < 1e-6:
        right = Vector((1, 0, 0))
    right.normalize()
    up = d.cross(right)
    return right, up, d


def place_camera(cam, target, direction, distance, right_hint=None):
    right, up, d = camera_basis(direction, right_hint)
    rot = Matrix((right, up, d)).transposed()
    cam.matrix_world = Matrix.Translation(Vector(target) + d * distance) @ rot.to_4x4()


def fit_distance(corners, target, direction, lens_mm, aspect, margin=1.1, sensor=36.0, right_hint=None):
    """Distance along `direction` (unit, target to eye) so all corners fit the frame."""
    right, up, d = camera_basis(direction, right_hint)
    half_w = sensor / 2.0 / lens_mm
    half_h = half_w / aspect
    best = 0.0
    for c in corners:
        r = Vector(c) - Vector(target)
        x, y, z = r.dot(right), r.dot(up), r.dot(d)
        best = max(best, z + abs(x) * margin / half_w, z + abs(y) * margin / half_h)
    return best


def bbox_world(objs):
    pts = []
    for o in objs:
        if o.type != "MESH":
            continue
        for c in o.bound_box:
            pts.append(o.matrix_world @ Vector(c))
    lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
    hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
    corners = [Vector((x, y, z)) for x in (lo.x, hi.x) for y in (lo.y, hi.y) for z in (lo.z, hi.z)]
    return lo, hi, corners


def add_camera(scene, lens_mm=35.0):
    cd = bpy.data.cameras.new("cam")
    cd.lens = lens_mm
    cd.sensor_fit = "HORIZONTAL"
    cd.sensor_width = 36.0
    cd.clip_start = 0.01
    cd.clip_end = 50.0
    cam = bpy.data.objects.new("cam", cd)
    scene.collection.objects.link(cam)
    scene.camera = cam
    return cam


def add_caption(scene, cam, text, corner="bl", size=0.032, name="caption"):
    """Text glued to the camera, `size` = cap height as a fraction of the frame width."""
    cu = bpy.data.curves.new(name, "FONT")
    cu.body = text
    cu.align_x = "LEFT" if corner in ("bl", "tl") else "RIGHT"
    cu.align_y = "BOTTOM" if corner in ("bl", "br") else "TOP"
    o = bpy.data.objects.new(name, cu)
    o.data.materials.append(material("caption"))
    scene.collection.objects.link(o)
    o.parent = cam
    o.visible_shadow = False
    dist = 0.05
    w = dist * cam.data.sensor_width / cam.data.lens
    h = w * scene.render.resolution_y / scene.render.resolution_x
    pad = 0.025 * w
    x = -w / 2 + pad if corner in ("bl", "tl") else w / 2 - pad
    y = -h / 2 + pad if corner in ("bl", "br") else h / 2 - pad
    o.location = (x, y, -dist)
    s = size * w
    o.scale = (s, s, s)
    return o


def setup_render(scene, engine, res=(1280, 720), samples=16):
    scene.render.resolution_x, scene.render.resolution_y = res
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    scene.view_settings.view_transform = "Standard"
    scene.view_settings.look = "None"
    if scene.world is None:
        scene.world = bpy.data.worlds.new("world")
    if engine == "EEVEE":
        scene.render.engine = "BLENDER_EEVEE"
        ee = scene.eevee
        ee.taa_render_samples = samples
        if hasattr(ee, "use_raytracing"):
            ee.use_raytracing = False
        if hasattr(ee, "use_shadows"):
            ee.use_shadows = True
        w = scene.world
        w.use_nodes = True
        bg = w.node_tree.nodes.get("Background")
        if bg is not None:
            bg.inputs["Color"].default_value = (0.80, 0.81, 0.82, 1.0)
            bg.inputs["Strength"].default_value = 0.45
        w.color = (0.80, 0.81, 0.82)
    else:
        scene.render.engine = "BLENDER_WORKBENCH"
        sh = scene.display.shading
        sh.light = "STUDIO"
        sh.color_type = "MATERIAL"
        sh.show_shadows = False
        sh.show_cavity = False
        sh.show_object_outline = False
        sh.show_specular_highlight = True
        sh.background_type = "WORLD"
        scene.world.color = (0.96, 0.96, 0.955)


def add_lights(scene, target, key_dir, dist=2.5):
    """Soft key area light from key_dir (unit vector from target), a broad fill opposite."""
    target = Vector(target)
    kd = Vector(key_dir).normalized()
    side = kd.cross(Vector((0, 0, 1)))
    if side.length < 1e-6:
        side = Vector((1, 0, 0))
    side.normalize()
    key_pos = target + (kd + side * 0.6 + Vector((0, 0, 0.9))).normalized() * dist
    fill_pos = target + (kd - side * 1.2 + Vector((0, 0, 0.3))).normalized() * dist
    rim_pos = target + (-kd + Vector((0, 0, 0.8))).normalized() * dist
    for name, pos, energy, size in (("key", key_pos, 70.0, 1.6), ("fill", fill_pos, 22.0, 3.0), ("rim", rim_pos, 30.0, 1.0)):
        ld = bpy.data.lights.new(name, "AREA")
        ld.energy = energy
        ld.size = size
        if hasattr(ld, "use_shadow"):
            ld.use_shadow = name != "fill"
        o = bpy.data.objects.new(name, ld)
        scene.collection.objects.link(o)
        look_at(o, pos, target)
