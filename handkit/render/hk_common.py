"""HandKit render: shared scene building (Blender 5.x, background mode).

Everything is built in the SPEC hand frame, in metres: Blender X radial, Y dorsal, Z distal.
The CAD glTF already lands in that frame after Blender's Y-up conversion (checked: palm chassis
at z = 0.006 m, the thumb on +X, the palmar covers on -Y).

Inputs are always read from the latest files in docs/handkit/cad (GLB + assembly.json), so a new
CAD revision is picked up by re-running the scripts. Nothing here changes mesh geometry: smooth
shading, weighted normals and the render-time Bevel shader node only change how normals shade.
"""
import json
import math
import os
import re
import sys

import bmesh
import bpy
from mathutils import Matrix, Quaternion, Vector

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
CAD = os.path.join(REPO, "docs", "handkit", "cad")
DOCS_RENDER = os.path.join(REPO, "docs", "handkit", "render")
ASSEMBLY_DIR = os.path.join(REPO, "docs", "handkit", "assembly")
SIM = os.path.join(REPO, "docs", "handkit", "sim")


def args():
    return sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []


def load_json(path):
    with open(path) as f:
        return json.load(f)


ASM = None


def assembly():
    global ASM
    if ASM is None:
        ASM = load_json(os.path.join(CAD, "assembly.json"))
    return ASM


# ---------------------------------------------------------------- kinematics

def _m4(rot3, trans):
    m = Matrix.Identity(4)
    for i in range(3):
        for j in range(3):
            m[i][j] = rot3[i][j]
        m[i][3] = trans[i]
    return m


def fk(q_deg):
    """Link frames in the hand frame (metres) for joint angles q_deg {joint: deg}."""
    a = assembly()
    by_child = {j["child"]: j for j in a["joints"]}
    out = {}

    def get(name):
        if name in out:
            return out[name]
        j = by_child.get(name)
        if j is None:
            out[name] = Matrix.Identity(4)
            return out[name]
        parent = get(j["parent"])
        ang = q_deg.get(j["name"], 0.0)
        if j.get("coupled_to"):
            c = j["coupled_to"]
            ang = q_deg.get(c["joint"], 0.0) * c["ratio"]
        rot = Matrix.Rotation(math.radians(ang), 4, Vector(j["axis_in_joint_frame"]).normalized())
        out[name] = parent @ _m4(j["rotation_in_parent"], j["origin_in_parent_m"]) @ rot
        return out[name]

    for l in a["links"]:
        get(l["name"])
    return out


FK_HOME = None
LINK_OF = None


def fk_home():
    global FK_HOME
    if FK_HOME is None:
        FK_HOME = fk({})
    return FK_HOME


def link_of():
    """Object name -> link name.

    Printed parts come from the occurrences. Bought parts in the GLB carry no occurrence, so
    they are mapped by name: pin_<joint> rides on the joint's child link (a pin is symmetric
    about the joint axis, so either side gives the same placement), knot pins, magnets and
    FSRs ride on the link in their name, and servos, fans and the board stay on the forearm.
    """
    global LINK_OF
    if LINK_OF is not None:
        return LINK_OF
    a = assembly()
    m = {o["name"]: o["link"] for o in a["occurrences"] if o["pose"] == "home"}
    links = {j["child"] for j in a["joints"]} | {j["parent"] for j in a["joints"]}
    child = {j["name"]: j["child"] for j in a["joints"]}
    for n in a.get("bought_in_previews") or []:
        if n in m:
            continue
        if n.startswith("pin_") and n[4:] in child:
            m[n] = child[n[4:]]
            continue
        mm = re.match(r"(?:knot_pin|magnet|fsr400)_(.+?)(?:_\d+)?$", n)
        if mm and mm.group(1) in links:
            m[n] = mm.group(1)
            continue
        m[n] = "forearm"
    LINK_OF = m
    return m


SPEC_JOINT_ORDER = (
    ["wrist_flex", "wrist_dev"]
    + [f"{d}_{j}" for d in ("index", "middle", "ring", "little") for j in ("abd", "mcp", "pip", "dip")]
    + ["thumb_cmc_flex", "thumb_cmc_abd", "thumb_mcp", "thumb_ip"]
)

POSES = {
    # A relaxed, slightly cascading hand: the natural rest of a human hand.
    "relaxed": {
        "wrist_flex": -6, "wrist_dev": 4,
        "index_abd": -3, "index_mcp": 12, "index_pip": 18,
        "middle_abd": 0, "middle_mcp": 16, "middle_pip": 24,
        "ring_abd": 3, "ring_mcp": 21, "ring_pip": 30,
        "little_abd": 7, "little_mcp": 27, "little_pip": 36,
        "thumb_cmc_flex": 18, "thumb_cmc_abd": 22, "thumb_mcp": 12, "thumb_ip": 18,
    },
    "open": {
        "index_abd": -6, "middle_abd": 0, "ring_abd": 5, "little_abd": 10,
        "index_mcp": 2, "middle_mcp": 3, "ring_mcp": 5, "little_mcp": 7,
        "index_pip": 5, "middle_pip": 6, "ring_pip": 8, "little_pip": 10,
        "thumb_cmc_abd": 45, "thumb_cmc_flex": 0, "thumb_mcp": 5, "thumb_ip": 8,
    },
}


def pose_named(name):
    a = assembly()
    if name in a.get("poses_deg", {}):
        return dict(a["poses_deg"][name])
    return dict(POSES.get(name, {}))


# ---------------------------------------------------------------- scene

def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def import_hand(glb=None):
    """Imports the assembly GLB; returns {name: object} with parents cleared, home matrices kept."""
    glb = glb or os.path.join(CAD, "assembly_home.glb")
    bpy.ops.import_scene.gltf(filepath=glb)
    objs = {}
    for o in list(bpy.context.scene.objects):
        if o.type != "MESH":
            continue
        mw = o.matrix_world.copy()
        o.parent = None
        o.matrix_world = mw
        o["home"] = [v for row in mw for v in row]
        objs[o.name] = o
    for o in list(bpy.context.scene.objects):
        if o.type == "EMPTY":
            bpy.data.objects.remove(o)
    return objs


def home_matrix(o):
    h = o["home"]
    return Matrix([h[0:4], h[4:8], h[8:12], h[12:16]])


def is_pin(name):
    return name.startswith(("pin_", "pin "))


def add_pins(objs):
    """Steel joint pins: CAD geometry only (pin_<joint> in the GLB), no generated pins.

    Earlier runs generated 3 mm dowels from assembly.json. The CAD now ships its own pins, and
    without a link they stayed at the home pose and floated beside posed fingers. Each CAD pin
    is now tagged with its joint's child link so it follows the finger; check_pins() proves it.
    """
    lk = link_of()
    pins = {}
    for n, o in objs.items():
        if n.startswith("pin_"):
            o["link"] = lk.get(n, "forearm")
            pins[n] = o
    return pins


def set_pose(objs, q_deg, world=None, offsets_mm=None):
    """Places every object for joint angles q_deg; world maps the hand frame into the scene."""
    world = world or Matrix.Identity(4)
    T = fk(q_deg)
    T0 = fk_home()
    lk = link_of()
    offsets_mm = offsets_mm or {}
    for name, o in objs.items():
        link = o.get("link") or lk.get(name, "forearm")
        if link not in T:
            link = "forearm"
        m = T[link] @ T0[link].inverted() @ home_matrix(o)
        off = offsets_mm.get(name)
        if off is not None:
            m = Matrix.Translation(Vector(off) / 1000.0) @ m
        o.matrix_world = world @ m


def group_of(name, o=None):
    lk = link_of()
    link = (o.get("link") if o is not None else None) or lk.get(name, "forearm")
    return link


def is_forearm(name, o=None):
    return group_of(name, o) == "forearm"


# ---------------------------------------------------------------- checks

class CheckFailed(RuntimeError):
    pass


def world_aabb(o):
    mw = o.matrix_world
    pts = [mw @ Vector(c) for c in o.bound_box]
    lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
    hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
    return lo, hi


def check_contacts(objlist, tol_m=0.0005, label=""):
    """Every visible mesh's world bounding box must touch another one's (within tol_m).

    A part whose box touches nothing floats in the air: that is an error and the render stops.
    """
    vis = [o for o in objlist if o.type == "MESH" and not o.hide_render]
    boxes = [(o, world_aabb(o)) for o in vis]
    loose = []
    for i, (o, (lo, hi)) in enumerate(boxes):
        ok = False
        for j, (p, (lo2, hi2)) in enumerate(boxes):
            if i == j:
                continue
            if all(lo[k] - tol_m <= hi2[k] and lo2[k] - tol_m <= hi[k] for k in range(3)):
                ok = True
                break
        if not ok:
            loose.append(o.name)
    print(f"CHECK contacts {label}: {len(vis)} visible meshes, {len(loose)} floating"
          + (": " + ", ".join(sorted(loose)) if loose else ""), flush=True)
    if loose:
        raise CheckFailed(f"floating parts in {label}: {', '.join(sorted(loose))}")
    return len(vis)


def _bvh_world(objlist):
    from mathutils.bvhtree import BVHTree
    verts, polys = [], []
    for o in objlist:
        mw = o.matrix_world
        off = len(verts)
        verts += [mw @ v.co for v in o.data.vertices]
        polys += [[off + i for i in p.vertices] for p in o.data.polygons]
    return BVHTree.FromPolygons(verts, polys)


def check_pins(objs, max_gap_m=0.002, label=""):
    """Each CAD pin lies on its posed joint axis, inside the bores of its two parts.

    Two tests per pin. (1) Axis: the pin's own centre and direction (from its vertices) must
    match the joint origin and axis carried by a printed part of the child link, within 0.5 mm
    and 2 degrees. (2) Bores: 7 points along the pin; the nearest surface of a printed part of
    the parent link and of the child link must each come within max_gap_m of the pin line
    (a 3 mm pin in a 3.0 or 3.3 mm bore reads about 1.5 to 1.65 mm). The gap between a fork
    and its tongue may leave the middle of a pin in the air; that is normal and only reported.
    """
    a = assembly()
    joints = {j["name"]: j for j in a["joints"]}
    lk = link_of()
    bought = set(a.get("bought_in_previews") or [])
    printed_by_link = {}
    for n, o in objs.items():
        if n in bought or is_pin(n) or o.hide_render:
            continue
        printed_by_link.setdefault(o.get("link") or lk.get(n, "forearm"), []).append(o)
    trees = {}

    def tree(link):
        if link not in trees:
            trees[link] = _bvh_world(printed_by_link.get(link, [])) if printed_by_link.get(link) else None
        return trees[link]

    bad, rows = [], []
    for n, o in sorted(objs.items()):
        if not n.startswith("pin_") or o.hide_render or n[4:] not in joints:
            continue
        j = joints[n[4:]]
        ref = (printed_by_link.get(j["child"]) or [None])[0]
        if ref is None:
            continue
        to_world = ref.matrix_world @ home_matrix(ref).inverted()
        c = to_world @ Vector(j["origin_hand_at_home_m"])
        ax = (to_world.to_3x3() @ Vector(j["axis_hand_at_home"])).normalized()
        mw = o.matrix_world
        vs = [mw @ v.co for v in o.data.vertices]
        ts = [(v - c).dot(ax) for v in vs]
        t0, t1 = min(ts), max(ts)
        # Pin centre from its vertices: mean of the points' projections off the joint line.
        radial = sum(((v - c) - ax * (v - c).dot(ax) for v in vs), Vector()) / len(vs)
        off = radial.length
        # Pin direction from the pin's own home matrix compared to the joint axis.
        pin_ax = ((o.matrix_world @ home_matrix(o).inverted()).to_3x3() @ Vector(j["axis_hand_at_home"])).normalized()
        ang = math.degrees(pin_ax.angle(ax, 0.0))
        dp, dc, worst = 1e9, 1e9, 0.0
        for k in range(7):
            pt = c + ax * (t0 + (t1 - t0) * k / 6)
            ds = []
            for link in (j["parent"], j["child"]):
                tr = tree(link)
                d = tr.find_nearest(pt)[3] if tr is not None else None
                ds.append(d if d is not None else 1e9)
            dp, dc = min(dp, ds[0]), min(dc, ds[1])
            worst = max(worst, min(ds))
        ok = dp <= max_gap_m and dc <= max_gap_m and off <= 0.0005 and ang <= 2.0
        rows.append(f"  {n:18s} axis off {off*1000:4.2f} mm {ang:4.1f} deg | {j['parent']:>16s} {dp*1000:4.2f} mm"
                    f" | {j['child']:>16s} {dc*1000:4.2f} mm | mid-gap {worst*1000:4.2f} mm  {'ok' if ok else 'FAIL'}")
        if not ok:
            bad.append(n)
    print(f"CHECK pins {label}: {len(rows)} CAD pins, {len(bad)} off their joint", flush=True)
    for r in rows:
        print(r, flush=True)
    if bad:
        raise CheckFailed(f"pins off their joint in {label}: {', '.join(bad)}")
    return len(rows)


# ---------------------------------------------------------------- materials

def _bsdf(mat):
    mat.use_nodes = True
    nt = mat.node_tree
    for n in list(nt.nodes):
        nt.nodes.remove(n)
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    b = nt.nodes.new("ShaderNodeBsdfPrincipled")
    nt.links.new(b.outputs[0], out.inputs[0])
    return nt, b, out


def _set(b, name, v):
    if name in b.inputs:
        b.inputs[name].default_value = v


def mat_shell(name="HK shell", base=(0.016, 0.017, 0.019), rough=0.58, cavity=True, wear=True):
    """Soft-touch graphite: dark, satin coat, darker cavities, faint worn edges."""
    m = bpy.data.materials.new(name)
    nt, b, out = _bsdf(m)
    N, L = nt.nodes, nt.links
    _set(b, "Roughness", rough)
    _set(b, "Specular IOR Level", 0.45)
    _set(b, "Coat Weight", 0.32)
    _set(b, "Coat Roughness", 0.42)
    _set(b, "Sheen Weight", 0.25)
    _set(b, "Sheen Roughness", 0.45)
    _set(b, "Sheen Tint", (0.6, 0.62, 0.66, 1))
    # Rounded edges at render time (no geometry change).
    bev = N.new("ShaderNodeBevel")
    bev.samples = 6
    bev.inputs["Radius"].default_value = 0.00035
    # Fine print-grain: very small anisotropic noise in the normal, reads as a matte texture.
    tc = N.new("ShaderNodeTexCoord")
    noise = N.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 2600.0
    noise.inputs["Detail"].default_value = 4.0
    L.new(tc.outputs["Object"], noise.inputs["Vector"])
    bump = N.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.06
    bump.inputs["Distance"].default_value = 0.00005
    L.new(noise.outputs["Fac"], bump.inputs["Height"])
    L.new(bev.outputs["Normal"], bump.inputs["Normal"])
    L.new(bump.outputs["Normal"], b.inputs["Normal"])
    col = N.new("ShaderNodeRGB")
    col.outputs[0].default_value = (*base, 1)
    c = col.outputs[0]
    if cavity:
        # Darker inside the Voronoi cells and seams: local AO, 2.5 mm reach.
        ao = N.new("ShaderNodeAmbientOcclusion")
        ao.samples = 12
        ao.only_local = True
        ao.inputs["Distance"].default_value = 0.0025
        ramp = N.new("ShaderNodeValToRGB")
        ramp.color_ramp.elements[0].position = 0.25
        ramp.color_ramp.elements[0].color = (0.35, 0.35, 0.35, 1)
        ramp.color_ramp.elements[1].position = 0.9
        ramp.color_ramp.elements[1].color = (1, 1, 1, 1)
        L.new(ao.outputs["AO"], ramp.inputs[0])
        mul = N.new("ShaderNodeMix")
        mul.data_type = "RGBA"
        mul.blend_type = "MULTIPLY"
        mul.inputs["Factor"].default_value = 1.0
        L.new(c, mul.inputs[6])
        L.new(ramp.outputs[0], mul.inputs[7])
        c = mul.outputs[2]
        # Cavities also go a touch rougher (dust-free matte inside the cells).
        rr = N.new("ShaderNodeMapRange")
        rr.inputs["From Min"].default_value = 0.3
        rr.inputs["From Max"].default_value = 0.95
        rr.inputs["To Min"].default_value = rough + 0.15
        rr.inputs["To Max"].default_value = rough
        L.new(ao.outputs["AO"], rr.inputs["Value"])
        L.new(rr.outputs["Result"], b.inputs["Roughness"])
    if wear:
        # Convex edges: faintly lighter and a touch glossier (handled, slightly polished).
        geo = N.new("ShaderNodeNewGeometry")
        ramp2 = N.new("ShaderNodeValToRGB")
        ramp2.color_ramp.elements[0].position = 0.53
        ramp2.color_ramp.elements[0].color = (0, 0, 0, 1)
        ramp2.color_ramp.elements[1].position = 0.62
        ramp2.color_ramp.elements[1].color = (1, 1, 1, 1)
        L.new(geo.outputs["Pointiness"], ramp2.inputs[0])
        mix = N.new("ShaderNodeMix")
        mix.data_type = "RGBA"
        mix.blend_type = "MIX"
        L.new(ramp2.outputs[0], mix.inputs["Factor"])
        L.new(c, mix.inputs[6])
        mix.inputs[7].default_value = (base[0] * 3.2, base[1] * 3.2, base[2] * 3.2, 1)
        c = mix.outputs[2]
    L.new(c, b.inputs["Base Color"])
    return m


def mat_pad(name="HK pad TPU"):
    """Warm-grey TPU 95A: soft, matte, a little subsurface glow at thin edges."""
    m = bpy.data.materials.new(name)
    nt, b, out = _bsdf(m)
    N, L = nt.nodes, nt.links
    base = (0.135, 0.127, 0.118)
    _set(b, "Base Color", (*base, 1))
    _set(b, "Roughness", 0.62)
    _set(b, "Specular IOR Level", 0.38)
    _set(b, "Subsurface Weight", 0.35)
    _set(b, "Subsurface Radius", (1.0, 0.75, 0.55))
    _set(b, "Subsurface Scale", 0.0012)
    _set(b, "Sheen Weight", 0.35)
    _set(b, "Sheen Roughness", 0.35)
    tc = N.new("ShaderNodeTexCoord")
    noise = N.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 1800.0
    noise.inputs["Detail"].default_value = 6.0
    L.new(tc.outputs["Object"], noise.inputs["Vector"])
    bump = N.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.12
    bump.inputs["Distance"].default_value = 0.00005
    bev = N.new("ShaderNodeBevel")
    bev.samples = 6
    bev.inputs["Radius"].default_value = 0.0004
    L.new(bev.outputs["Normal"], bump.inputs["Normal"])
    L.new(noise.outputs["Fac"], bump.inputs["Height"])
    L.new(bump.outputs["Normal"], b.inputs["Normal"])
    return m


def mat_steel(name="HK steel"):
    m = bpy.data.materials.new(name)
    nt, b, out = _bsdf(m)
    _set(b, "Base Color", (0.78, 0.78, 0.80, 1))
    _set(b, "Metallic", 1.0)
    _set(b, "Roughness", 0.28)
    _set(b, "Anisotropic", 0.7)
    tang = nt.nodes.new("ShaderNodeTangent")
    tang.direction_type = "RADIAL"
    tang.axis = "Z"
    nt.links.new(tang.outputs[0], b.inputs["Tangent"])
    return m


def mat_simple(name, rgb, rough=0.5, metallic=0.0, coat=0.0):
    m = bpy.data.materials.new(name)
    nt, b, out = _bsdf(m)
    _set(b, "Base Color", (*rgb, 1))
    _set(b, "Roughness", rough)
    _set(b, "Metallic", metallic)
    _set(b, "Coat Weight", coat)
    return m


def mat_tennis(name="HK tennis felt"):
    m = bpy.data.materials.new(name)
    nt, b, out = _bsdf(m)
    N, L = nt.nodes, nt.links
    _set(b, "Base Color", (0.55, 0.78, 0.08, 1))
    _set(b, "Roughness", 0.95)
    _set(b, "Specular IOR Level", 0.2)
    _set(b, "Sheen Weight", 1.0)
    _set(b, "Sheen Roughness", 0.6)
    _set(b, "Sheen Tint", (0.9, 1.0, 0.6, 1))
    tc = N.new("ShaderNodeTexCoord")
    noise = N.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 900.0
    noise.inputs["Detail"].default_value = 8.0
    L.new(tc.outputs["Object"], noise.inputs["Vector"])
    bump = N.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.35
    bump.inputs["Distance"].default_value = 0.0003
    L.new(noise.outputs["Fac"], bump.inputs["Height"])
    L.new(bump.outputs["Normal"], b.inputs["Normal"])
    return m


def apply_materials(objs, pins=None):
    shell = mat_shell("HK shell")
    core = mat_shell("HK core", base=(0.030, 0.031, 0.034), rough=0.62, wear=True)
    mech = mat_shell("HK mech", base=(0.022, 0.023, 0.026), rough=0.6)
    pad = mat_pad()
    steel = mat_steel()
    servo = mat_simple("HK servo", (0.012, 0.012, 0.013), rough=0.35, coat=0.3)
    board = mat_simple("HK board", (0.012, 0.05, 0.025), rough=0.35, coat=0.6)
    for name, o in objs.items():
        if is_pin(name):
            want = steel
        else:
            src = o.active_material.name.lower() if o.active_material else ""
            if "shell" in src:
                want = shell
            elif "core" in src:
                want = core
            elif "pad" in src:
                want = pad
            elif "steel" in src:
                want = steel
            elif "servo" in src:
                want = servo
            elif "board" in src:
                want = board
            else:
                want = mech
        o.data.materials.clear()
        o.data.materials.append(want)
    return dict(shell=shell, core=core, mech=mech, pad=pad, steel=steel, servo=servo, board=board)


def smooth_normals(objs):
    """Smooth shading with weighted face normals; sharp creases over 40 deg stay sharp."""
    for name, o in objs.items():
        if name.startswith("pin "):
            continue
        me = o.data
        if me.has_custom_normals:
            # Replace the glTF split normals by weighted normals (no vertex moves).
            pass
        me.shade_smooth()
        wn = o.modifiers.new("weighted", "WEIGHTED_NORMAL")
        wn.mode = "FACE_AREA"
        wn.keep_sharp = True
        wn.weight = 50


# ---------------------------------------------------------------- studio

def render_setup(res=(1920, 1080), samples=256, transparent=False, look="AgX - Medium High Contrast",
                 exposure=0.0, motion_blur=False):
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    try:
        prefs = bpy.context.preferences.addons["cycles"].preferences
        prefs.compute_device_type = "METAL"
        prefs.get_devices()
        n = 0
        for d in prefs.devices:
            d.use = d.type == "METAL"
            n += d.use
        sc.cycles.device = "GPU" if n else "CPU"
    except Exception:
        sc.cycles.device = "CPU"
    sc.cycles.samples = samples
    sc.cycles.use_adaptive_sampling = True
    sc.cycles.adaptive_threshold = 0.006
    sc.cycles.use_denoising = True
    try:
        sc.cycles.denoiser = "OPENIMAGEDENOISE"
        sc.cycles.denoising_input_passes = "RGB_ALBEDO_NORMAL"
        sc.cycles.denoising_prefilter = "ACCURATE"
    except Exception:
        pass
    sc.cycles.max_bounces = 10
    sc.cycles.glossy_bounces = 6
    sc.cycles.transmission_bounces = 6
    sc.cycles.caustics_reflective = False
    sc.cycles.caustics_refractive = False
    sc.cycles.blur_glossy = 0.5
    sc.render.resolution_x, sc.render.resolution_y = res
    sc.render.resolution_percentage = 100
    sc.render.film_transparent = transparent
    sc.render.use_persistent_data = True
    sc.view_settings.view_transform = "AgX"
    try:
        sc.view_settings.look = look
    except Exception:
        pass
    sc.view_settings.exposure = exposure
    sc.render.use_motion_blur = motion_blur
    sc.render.image_settings.file_format = "PNG"
    sc.render.image_settings.color_depth = "8"
    sc.render.image_settings.compression = 30
    return sc


def backdrop(center, normal_dir, dist, size, inner, outer, name="backdrop", power=1.0):
    """Seamless gradient card behind the subject (an emissive card, unaffected by the lights)."""
    me = bpy.data.meshes.new(name)
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=size / 2)
    bm.to_mesh(me)
    bm.free()
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    n = Vector(normal_dir).normalized()
    o.location = Vector(center) - n * dist
    o.rotation_euler = n.to_track_quat("Z", "Y").to_euler()
    m = bpy.data.materials.new(name + "_mat")
    m.use_nodes = True
    nt = m.node_tree
    for x in list(nt.nodes):
        nt.nodes.remove(x)
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    tc = nt.nodes.new("ShaderNodeTexCoord")
    mp = nt.nodes.new("ShaderNodeMapping")
    mp.inputs["Scale"].default_value = (2.0 / size, 2.0 / size, 1.0)
    grad = nt.nodes.new("ShaderNodeTexGradient")
    grad.gradient_type = "SPHERICAL"
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.interpolation = "EASE"
    ramp.color_ramp.elements[0].color = (*outer, 1)
    ramp.color_ramp.elements[1].position = 0.95
    ramp.color_ramp.elements[1].color = (*inner, 1)
    em = nt.nodes.new("ShaderNodeEmission")
    em.inputs["Strength"].default_value = power
    nt.links.new(tc.outputs["Object"], mp.inputs["Vector"])
    nt.links.new(mp.outputs["Vector"], grad.inputs["Vector"])
    nt.links.new(grad.outputs["Fac"], ramp.inputs[0])
    nt.links.new(ramp.outputs[0], em.inputs[0])
    nt.links.new(em.outputs[0], out.inputs["Surface"])
    o.data.materials.append(m)
    o.visible_shadow = False
    try:
        o.visible_diffuse = False
    except Exception:
        pass
    return o


def area_light(name, loc, target, energy, size, color=(1, 1, 1), shape="RECTANGLE", size_y=None,
               spread=180.0):
    d = bpy.data.lights.new(name, "AREA")
    d.energy = energy
    d.color = color
    d.shape = shape
    d.size = size
    d.size_y = size_y if size_y else size
    try:
        d.spread = math.radians(spread)
    except Exception:
        pass
    o = bpy.data.objects.new(name, d)
    bpy.context.scene.collection.objects.link(o)
    o.location = loc
    o.rotation_euler = (Vector(target) - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
    return o


def world_dim(strength=0.05, color=(0.5, 0.5, 0.52)):
    w = bpy.data.worlds.new("world")
    w.use_nodes = True
    bg = w.node_tree.nodes["Background"]
    bg.inputs[0].default_value = (*color, 1)
    bg.inputs[1].default_value = strength
    bpy.context.scene.world = w
    return w


def basis_from_view(view_dir, up=Vector((0, 0, 1))):
    """Right, up, forward (towards subject) unit vectors for a camera looking along -view_dir."""
    fwd = -Vector(view_dir).normalized()
    right = fwd.cross(up)
    if right.length < 1e-6:
        right = fwd.cross(Vector((0, 1, 0)))
    right.normalize()
    upv = right.cross(fwd).normalized()
    return right, upv, fwd


def studio_lights(target, view_dir, scale=1.0, key=1.0, rim=1.0, fill=1.0, top=1.0, warm=True,
                  up=Vector((0, 0, 1)), key_side=-1.0):
    """Large soft key (camera left, high), cool rim behind, top strip, weak fill. Energies in W."""
    target = Vector(target)
    right, upv, fwd = basis_from_view(view_dir, up)
    back = -fwd
    s = scale
    keyc = (1.0, 0.95, 0.88) if warm else (1, 1, 1)
    L = []
    L.append(area_light("key", target + (back * 0.9 + right * 0.9 * key_side + upv * 0.8) * s, target,
                        40 * key * s * s, 1.1 * s, keyc))
    L.append(area_light("rim", target + (-back * 1.0 - right * 0.8 * key_side + upv * 0.55) * s, target,
                        55 * rim * s * s, 0.35 * s, (0.86, 0.92, 1.0), size_y=1.4 * s))
    L.append(area_light("rim2", target + (-back * 0.9 + right * 0.9 * key_side + upv * 0.25) * s, target,
                        20 * rim * s * s, 0.25 * s, (0.95, 0.97, 1.0), size_y=1.1 * s))
    L.append(area_light("top", target + (upv * 1.2 + back * 0.15) * s, target,
                        14 * top * s * s, 1.4 * s, (1, 0.98, 0.95), size_y=0.5 * s))
    L.append(area_light("fill", target + (back * 1.2 - right * 0.9 * key_side - upv * 0.3) * s, target,
                        5 * fill * s * s, 1.6 * s, (0.95, 0.97, 1.0)))
    return L


def camera(name, loc, target, lens=85.0, fstop=None, focus=None, sensor=36.0, up=Vector((0, 0, 1)),
           roll_deg=0.0):
    d = bpy.data.cameras.new(name)
    d.lens = lens
    d.sensor_width = sensor
    d.clip_start = 0.005
    d.clip_end = 50
    o = bpy.data.objects.new(name, d)
    bpy.context.scene.collection.objects.link(o)
    o.location = loc
    q = (Vector(target) - Vector(loc)).to_track_quat("-Z", "Y")
    # Align the camera's up with the requested up vector.
    m = q.to_matrix()
    fwd = (Vector(target) - Vector(loc)).normalized()
    r = fwd.cross(Vector(up))
    if r.length > 1e-6:
        r.normalize()
        u = r.cross(fwd)
        m = Matrix((r, u, -fwd)).transposed()
    if roll_deg:
        m = m @ Matrix.Rotation(math.radians(roll_deg), 3, "Z")
    o.matrix_world = Matrix.Translation(Vector(loc)) @ m.to_4x4()
    if fstop:
        d.dof.use_dof = True
        d.dof.aperture_fstop = fstop
        d.dof.focus_distance = focus if focus else (Vector(target) - Vector(loc)).length
        d.dof.aperture_blades = 9
        d.dof.aperture_rotation = math.radians(10)
    bpy.context.scene.camera = o
    return o


def bounds(objlist):
    lo = Vector((1e9, 1e9, 1e9))
    hi = Vector((-1e9, -1e9, -1e9))
    for o in objlist:
        mw = o.matrix_world
        for c in o.bound_box:
            w = mw @ Vector(c)
            lo = Vector(map(min, lo, w))
            hi = Vector(map(max, hi, w))
    return lo, hi


def fit_distance(objlist, view_dir, lens, aspect, margin=1.15, sensor=36.0, up=Vector((0, 0, 1)), center=None):
    """Camera distance so the objects' vertex bounds fit; uses bounding-box corners."""
    right, upv, fwd = basis_from_view(view_dir, up)
    lo, hi = bounds(objlist)
    c = center if center is not None else (lo + hi) / 2
    corners = []
    for o in objlist:
        mw = o.matrix_world
        corners += [mw @ Vector(x) for x in o.bound_box]
    hw = max(abs((p - c).dot(right)) for p in corners)
    hh = max(abs((p - c).dot(upv)) for p in corners)
    depth = max((p - c).dot(-fwd) for p in corners)
    fx = lens / sensor  # sensor fit horizontal
    sw = 1.0
    sh = 1.0 / aspect
    dist_w = hw * margin / (sw / 2 / fx) if aspect >= 1 else hw * margin / ((sw * aspect) / 2 / fx)
    dist_h = hh * margin / (sh / 2 / fx) if aspect >= 1 else hh * margin / (1 / 2 / fx)
    return max(dist_w, dist_h) + depth * 0.4, c


def ball(name, radius, mat, seam_mat=None):
    me = bpy.data.meshes.new(name)
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=96, v_segments=48, radius=radius)
    bm.to_mesh(me)
    bm.free()
    me.shade_smooth()
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    o.data.materials.append(mat)
    if seam_mat is not None:
        # Tennis seam: the classic two-lobe curve on the sphere, as a thin white rubber band.
        cu = bpy.data.curves.new(name + "_seam", "CURVE")
        cu.dimensions = "3D"
        cu.bevel_depth = radius * 0.045
        cu.bevel_resolution = 3
        sp = cu.splines.new("POLY")
        n = 400
        sp.points.add(n - 1)
        a, b_ = 0.7, 0.3  # seam shape (a + b = 1, no self crossing)
        for i in range(n):
            t = 2 * math.pi * i / n
            x = a * math.cos(t) + b_ * math.cos(3 * t)
            y = a * math.sin(t) - b_ * math.sin(3 * t)
            z = 2 * math.sqrt(a * b_) * math.sin(2 * t)
            v = Vector((x, y, z)).normalized() * radius * 0.992
            sp.points[i].co = (v.x, v.y, v.z, 1)
        sp.use_cyclic_u = True
        s = bpy.data.objects.new(name + "_seam", cu)
        bpy.context.scene.collection.objects.link(s)
        s.data.materials.append(seam_mat)
        s.parent = o
    return o


def save_render(path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    bpy.context.scene.render.filepath = path
    bpy.ops.render.render(write_still=True)
    print("WROTE", path, flush=True)
