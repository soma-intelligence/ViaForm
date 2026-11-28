"""viaform-report: generic photoreal render backend (Blender 5.x, Cycles, background mode).

    blender -b -noaudio --python-exit-code 1 -P blender_render.py -- scene.json

This script knows nothing about any project. Everything comes from the scene JSON written by
report/src/photo.rs (the schema is documented there, in the doc comment of `Scene`):

  sources   mesh files (GLB or STL), imported ONCE per run
  objects   which imported objects to keep (everything else is deleted), their placement right
            after import (`home`, project frame, mm) and their material class
  frames    one rendered image each: object matrices (project frame, mm, row-major 3 x 4),
            props (procedural spheres), camera, output path
  render    size, samples, motion blur, background, look

Placement. Blender's glTF importer already turns glTF Y-up into Z-up (vertices and node
matrices), and an STL lands at identity. Rather than re-deriving the importer's conventions, the
script uses the delta from the imported state: the JSON gives, per object, `home` = the project
placement (mm) of the object exactly as imported, and per frame the wanted placement M (mm).
The Blender world matrix (metres) is then  S^-1 . M . home^-1 . S . B_import  with S = scale 1000.
For a GLB object that sits at the glTF home this is exactly the imported matrix, whatever the
importer's axis conversion; a line `CHECK placement` reports how far the importer's matrix is
from the explicit conversion (x, y, z)_gltf -> (x, -z, y) times 1000, as a diagnostic.

Look. A dark low-key studio that rides with the camera, so every shot has the same light:
large warm soft key high on the camera's left, two cool rims behind, a top strip, a weak fill,
and a seamless emissive gradient card behind the subject that fills the whole frame (no floor,
no horizon: nothing else exists in the scene). Light energies scale with the square of the
camera distance, so the irradiance on the subject is the same at any framing. AgX, OIDN.
Materials by class, procedural micro detail only (noise bump, render-time bevel, local AO
cavity); no textures, no HDRI.

Progress lines on stdout: `TIME import <s>`, `WROTE <path>`, `TIME frame <i> <s>`, `DONE`.
"""
import json
import math
import os
import sys
import time

import bmesh
import bpy
from mathutils import Matrix, Vector

T_START = time.time()


def log(*a):
    print(*a, flush=True)


def args():
    return sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []


def m34(a, scale=1.0):
    """Row-major 3 x 4 (mm) to a Blender Matrix; translation multiplied by `scale`."""
    return Matrix((
        (a[0], a[1], a[2], a[3] * scale),
        (a[4], a[5], a[6], a[7] * scale),
        (a[8], a[9], a[10], a[11] * scale),
        (0.0, 0.0, 0.0, 1.0),
    ))


S_MM = Matrix.Diagonal((1000.0, 1000.0, 1000.0, 1.0))
S_M = Matrix.Diagonal((0.001, 0.001, 0.001, 1.0))
GLTF_TO_ZUP = Matrix(((1, 0, 0, 0), (0, 0, -1, 0), (0, 1, 0, 0), (0, 0, 0, 1)))


# ---------------------------------------------------------------- import

def import_sources(scene):
    """Imports every source once; returns {json object name: blender object}."""
    want = {}
    for o in scene["objects"]:
        want.setdefault(o["source"], {})[o.get("node") or o["name"]] = o
    kept = {}
    for si, src in enumerate(scene["sources"]):
        before = set(bpy.data.objects)
        path = src["path"]
        fmt = (src.get("format") or os.path.splitext(path)[1][1:]).lower()
        t0 = time.time()
        if fmt in ("glb", "gltf"):
            bpy.ops.import_scene.gltf(filepath=path)
        elif fmt == "stl":
            bpy.ops.wm.stl_import(filepath=path, global_scale=0.001)
        else:
            raise RuntimeError(f"unsupported source format {fmt}: {path}")
        new = [o for o in bpy.data.objects if o not in before]
        log(f"TIME import_source {si} {time.time() - t0:.1f} {len(new)} objects")
        # Flatten the hierarchy (keep world matrices).
        for o in new:
            mw = o.matrix_world.copy()
            o.parent = None
            o.matrix_world = mw
        names = want.get(si, {})
        # Blender caps names at 63 bytes and may add .001 on clashes.
        lookup = {}
        for o in new:
            lookup.setdefault(o.name, o)
            base = o.name.rsplit(".", 1)[0] if o.name[-4:-3] == "." and o.name[-3:].isdigit() else o.name
            lookup.setdefault(base, o)
        used = set()
        for node, spec in names.items():
            o = lookup.get(node) or lookup.get(node[:63])
            if o is None or o.type != "MESH":
                log(f"WARN object {node} not found in source {si}")
                continue
            if fmt == "stl" and len(names) == 1 and o is None:
                pass
            kept[spec["name"]] = o
            used.add(o)
        # STL: one object per file, matched whatever its name.
        if fmt == "stl" and len(names) == 1 and not used:
            mesh_objs = [o for o in new if o.type == "MESH"]
            if mesh_objs:
                spec = next(iter(names.values()))
                kept[spec["name"]] = mesh_objs[0]
                used.add(mesh_objs[0])
        for o in new:
            if o not in used:
                bpy.data.objects.remove(o, do_unlink=True)
    for me in list(bpy.data.meshes):
        if me.users == 0:
            bpy.data.meshes.remove(me)
    for ma in list(bpy.data.materials):
        if ma.users == 0:
            bpy.data.materials.remove(ma)
    return kept


def prepare_shading(objs):
    """Smooth shading; meshes without custom normals get sharp edges over 35 deg."""
    for o in objs.values():
        me = o.data
        if me.get("_vf_shaded"):
            continue
        me["_vf_shaded"] = True
        if not me.has_custom_normals:
            me.shade_smooth()
            try:
                me.set_sharp_from_angle(angle=math.radians(35))
            except Exception:
                pass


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


def _micro_normal(nt, b, scale, strength, distance, bevel_radius):
    """Render-time rounded edges (Bevel node) plus a fine noise bump, into the BSDF normal."""
    N, L = nt.nodes, nt.links
    bev = N.new("ShaderNodeBevel")
    bev.samples = 6
    bev.inputs["Radius"].default_value = bevel_radius
    tc = N.new("ShaderNodeTexCoord")
    noise = N.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = scale
    noise.inputs["Detail"].default_value = 4.0
    L.new(tc.outputs["Object"], noise.inputs["Vector"])
    bump = N.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = strength
    bump.inputs["Distance"].default_value = distance
    L.new(noise.outputs["Fac"], bump.inputs["Height"])
    L.new(bev.outputs["Normal"], bump.inputs["Normal"])
    L.new(bump.outputs["Normal"], b.inputs["Normal"])


def mat_printed(name, base, rough=0.58, coat=0.32, wear=True):
    """FDM print: satin coat, fine print grain, darker local-AO cavities, faint worn edges."""
    m = bpy.data.materials.new(name)
    nt, b, out = _bsdf(m)
    N, L = nt.nodes, nt.links
    _set(b, "Roughness", rough)
    _set(b, "Specular IOR Level", 0.45)
    _set(b, "Coat Weight", coat)
    _set(b, "Coat Roughness", 0.42)
    _set(b, "Sheen Weight", 0.25)
    _set(b, "Sheen Roughness", 0.45)
    _set(b, "Sheen Tint", (0.6, 0.62, 0.66, 1))
    _micro_normal(nt, b, 2600.0, 0.06, 0.00005, 0.00035)
    col = N.new("ShaderNodeRGB")
    col.outputs[0].default_value = (*base, 1)
    c = col.outputs[0]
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
    rr = N.new("ShaderNodeMapRange")
    rr.inputs["From Min"].default_value = 0.3
    rr.inputs["From Max"].default_value = 0.95
    rr.inputs["To Min"].default_value = rough + 0.15
    rr.inputs["To Max"].default_value = rough
    L.new(ao.outputs["AO"], rr.inputs["Value"])
    L.new(rr.outputs["Result"], b.inputs["Roughness"])
    if wear:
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
        mix.inputs[7].default_value = (min(base[0] * 3.2, 1), min(base[1] * 3.2, 1), min(base[2] * 3.2, 1), 1)
        c = mix.outputs[2]
    L.new(c, b.inputs["Base Color"])
    return m


def mat_pad(name, base):
    """Soft elastomer (TPU, silicone): matte, a little subsurface glow at thin edges."""
    m = bpy.data.materials.new(name)
    nt, b, out = _bsdf(m)
    _set(b, "Base Color", (*base, 1))
    _set(b, "Roughness", 0.62)
    _set(b, "Specular IOR Level", 0.38)
    _set(b, "Subsurface Weight", 0.35)
    _set(b, "Subsurface Radius", (1.0, 0.75, 0.55))
    _set(b, "Subsurface Scale", 0.0012)
    _set(b, "Sheen Weight", 0.35)
    _set(b, "Sheen Roughness", 0.35)
    _micro_normal(nt, b, 1800.0, 0.12, 0.00005, 0.0004)
    return m


def mat_steel(name):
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


def mat_tennis(name):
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


MATS = {}


def material(cls, color, metallic=0.0, roughness=None):
    """One material per (class, colour); colour is linear RGB."""
    rgb = tuple(round(float(c), 4) for c in (color or (0.5, 0.5, 0.5))[:3])
    key = (cls, rgb, round(metallic, 2), roughness)
    if key in MATS:
        return MATS[key]
    nm = f"vf_{cls}_{len(MATS)}"
    # Printed parts: the CAD colour is a flat display colour; a satin print with a coat reads
    # lighter than its albedo under the key, so the albedo is taken down to 60 %.
    if cls == "printed_dark":
        m = mat_printed(nm, tuple(c * 0.6 for c in rgb), rough=0.58, coat=0.32)
    elif cls == "printed_core":
        m = mat_printed(nm, tuple(c * 0.6 for c in rgb), rough=0.62, coat=0.18)
    elif cls == "soft_pad":
        m = mat_pad(nm, tuple(c * 0.8 for c in rgb))
    elif cls == "steel":
        m = mat_steel(nm)
    elif cls == "actuator":
        m = mat_simple(nm, rgb, rough=0.35, coat=0.3)
    elif cls == "electronics":
        m = mat_simple(nm, rgb, rough=0.35, coat=0.6)
    elif cls == "prop_tennis":
        m = mat_tennis(nm)
    elif cls == "prop_foam":
        m = mat_simple(nm, rgb if color else (0.85, 0.36, 0.12), rough=0.9)
    else:
        m = mat_simple(nm, rgb, rough=roughness if roughness is not None else 0.5, metallic=metallic)
    MATS[key] = m
    return m


def apply_materials(scene, objs):
    for spec in scene["objects"]:
        o = objs.get(spec["name"])
        if o is None:
            continue
        m = material(spec.get("material_class", "generic"), spec.get("color"), spec.get("metallic", 0.0), spec.get("roughness"))
        o.data.materials.clear()
        o.data.materials.append(m)


# ---------------------------------------------------------------- props

def make_sphere(name, radius, mat, seam_mat=None):
    me = bpy.data.meshes.new(name)
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=96, v_segments=48, radius=radius)
    bm.to_mesh(me)
    bm.free()
    me.shade_smooth()
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    o.data.materials.append(mat)
    parts = [o]
    if seam_mat is not None:
        # Tennis seam: the two-lobe curve on the sphere, a thin rubber band.
        cu = bpy.data.curves.new(name + "_seam", "CURVE")
        cu.dimensions = "3D"
        cu.bevel_depth = radius * 0.045
        cu.bevel_resolution = 3
        sp = cu.splines.new("POLY")
        n = 400
        sp.points.add(n - 1)
        a, b_ = 0.7, 0.3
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
        parts.append(s)
    return o


PROPS = {}


def prop_object(p):
    name = p["name"]
    if name in PROPS:
        return PROPS[name]
    r = p.get("radius_mm", 30.0) / 1000.0
    cls = p.get("material_class") or "prop_foam"
    if cls == "prop_tennis":
        o = make_sphere("prop_" + name, r, material("prop_tennis", None), mat_simple("prop_seam", (0.85, 0.85, 0.8), 0.6))
    else:
        o = make_sphere("prop_" + name, r, material(cls, p.get("color")))
    PROPS[name] = o
    return o


# ---------------------------------------------------------------- studio

def area_light(name, color, shape="RECTANGLE"):
    d = bpy.data.lights.new(name, "AREA")
    d.color = color
    d.shape = shape
    o = bpy.data.objects.new(name, d)
    bpy.context.scene.collection.objects.link(o)
    try:
        o.visible_camera = False
    except Exception:
        pass
    return o


def look_at(loc, target, up):
    fwd = (target - loc).normalized()
    r = fwd.cross(up)
    if r.length < 1e-9:
        r = fwd.cross(Vector((0, 1, 0)))
    r.normalize()
    u = r.cross(fwd).normalized()
    return Matrix.Translation(loc) @ Matrix((r, u, -fwd)).transposed().to_4x4()


class Studio:
    """Key, rims, top, fill and a gradient card, all placed from the camera each frame."""

    # (name, back, right (key side), up, energy W at s = 1, size x, size y, colour)
    LIGHTS = [
        ("key", 0.9, 0.9, 0.8, 40.0, 1.1, 1.1, (1.0, 0.95, 0.88)),
        ("rim", -1.0, -0.8, 0.55, 55.0, 0.35, 1.4, (0.86, 0.92, 1.0)),
        ("rim2", -0.9, 0.9, 0.25, 20.0, 0.25, 1.1, (0.95, 0.97, 1.0)),
        ("top", 0.15, 0.0, 1.2, 14.0, 1.4, 0.5, (1.0, 0.98, 0.95)),
        ("fill", 1.2, -0.9, -0.3, 5.0, 1.6, 1.6, (0.95, 0.97, 1.0)),
    ]

    def __init__(self, background):
        self.lights = [(spec, area_light("vf_" + spec[0], spec[7])) for spec in self.LIGHTS]
        light_bg = background == "light"
        inner = (0.82, 0.82, 0.83) if light_bg else (0.050, 0.049, 0.048)
        outer = (0.42, 0.42, 0.44) if light_bg else (0.006, 0.006, 0.007)
        self.card = self._card(inner, outer)
        w = bpy.data.worlds.new("vf_world")
        w.use_nodes = True
        bg = w.node_tree.nodes["Background"]
        bg.inputs[0].default_value = (0.5, 0.5, 0.52, 1)
        bg.inputs[1].default_value = 0.25 if light_bg else 0.025
        bpy.context.scene.world = w

    def _card(self, inner, outer):
        me = bpy.data.meshes.new("vf_backdrop")
        bm = bmesh.new()
        bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=0.5)
        bm.to_mesh(me)
        bm.free()
        o = bpy.data.objects.new("vf_backdrop", me)
        bpy.context.scene.collection.objects.link(o)
        m = bpy.data.materials.new("vf_backdrop")
        m.use_nodes = True
        nt = m.node_tree
        for x in list(nt.nodes):
            nt.nodes.remove(x)
        out = nt.nodes.new("ShaderNodeOutputMaterial")
        tc = nt.nodes.new("ShaderNodeTexCoord")
        mp = nt.nodes.new("ShaderNodeMapping")
        # Unit card (object space -0.5 .. 0.5): the spherical gradient reaches 0 at the edge.
        mp.inputs["Scale"].default_value = (2.0, 2.0, 1.0)
        grad = nt.nodes.new("ShaderNodeTexGradient")
        grad.gradient_type = "SPHERICAL"
        ramp = nt.nodes.new("ShaderNodeValToRGB")
        ramp.color_ramp.interpolation = "EASE"
        ramp.color_ramp.elements[0].color = (*outer, 1)
        ramp.color_ramp.elements[1].position = 0.95
        ramp.color_ramp.elements[1].color = (*inner, 1)
        em = nt.nodes.new("ShaderNodeEmission")
        em.inputs["Strength"].default_value = 1.0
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

    def place(self, eye, target, up, lens_mm, aspect, key=1.0, rim=1.0, fill=1.0, top=1.0):
        dist = (target - eye).length
        fwd = (target - eye).normalized()
        right = fwd.cross(up)
        if right.length < 1e-9:
            right = fwd.cross(Vector((0, 1, 0)))
        right.normalize()
        upv = right.cross(fwd).normalized()
        back = -fwd
        s = 0.75 * dist  # the HandKit studio was tuned at s = 0.75 for a 1 m camera distance
        gains = {"key": key, "rim": rim, "rim2": rim, "top": top, "fill": fill}
        for spec, o in self.lights:
            name, b, r, u, e, sx, sy, _c = spec
            loc = target + (back * b + right * r * -1.0 + upv * u) * s
            o.matrix_world = look_at(loc, target, upv)
            o.data.energy = e * gains[name] * s * s
            o.data.size = sx * s
            o.data.size_y = sy * s
        # Card behind the subject, normal toward the camera, covering the whole frustum. The
        # frame's half width spans 0.7 of the card's half size: the glow sits behind the
        # subject and falls toward near black at the frame corners whatever the lens.
        behind = dist * 1.6
        d_card = dist + behind
        half_w = d_card * 18.0 / lens_mm
        half = max(half_w, half_w / max(aspect, 1e-3)) * 1.0
        size = 2.0 * half / 0.7
        c = target + fwd * behind + upv * (0.08 * s)
        rot = Matrix((right, upv, back)).transposed().to_4x4()
        self.card.matrix_world = Matrix.Translation(c) @ rot @ Matrix.Diagonal((size, size, size, 1))
        return [o for _, o in self.lights] + [self.card]


# ---------------------------------------------------------------- render

def render_setup(r):
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    n = 0
    try:
        prefs = bpy.context.preferences.addons["cycles"].preferences
        prefs.compute_device_type = "METAL"
        prefs.get_devices()
        for d in prefs.devices:
            d.use = d.type == "METAL"
            n += d.use
    except Exception:
        pass
    sc.cycles.device = "GPU" if n else "CPU"
    log(f"DEVICE {sc.cycles.device}")
    sc.cycles.samples = int(r.get("samples", 64))
    sc.cycles.use_adaptive_sampling = True
    sc.cycles.adaptive_threshold = float(r.get("adaptive_threshold", 0.01))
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
    sc.render.resolution_x = int(r.get("width", 1920))
    sc.render.resolution_y = int(r.get("height", 1080))
    sc.render.resolution_percentage = 100
    sc.render.film_transparent = False
    sc.render.use_persistent_data = True
    sc.view_settings.view_transform = "AgX"
    try:
        sc.view_settings.look = r.get("look") or "AgX - Medium High Contrast"
    except Exception:
        pass
    sc.view_settings.exposure = float(r.get("exposure", 0.0))
    sc.render.use_motion_blur = bool(r.get("motion_blur", False))
    sc.render.motion_blur_shutter = float(r.get("shutter", 0.5))
    sc.render.fps = int(r.get("fps", 30))
    sc.render.image_settings.file_format = "PNG"
    sc.render.image_settings.color_mode = "RGB"
    sc.render.image_settings.color_depth = "8"
    sc.render.image_settings.compression = 30
    return sc


def make_camera():
    d = bpy.data.cameras.new("vf_cam")
    d.sensor_width = 36.0
    d.sensor_fit = "HORIZONTAL"
    o = bpy.data.objects.new("vf_cam", d)
    bpy.context.scene.collection.objects.link(o)
    bpy.context.scene.camera = o
    return o


def place_camera(cam, c, aspect):
    eye = Vector(c["eye"]) * 0.001
    target = Vector(c["target"]) * 0.001
    up = Vector(c.get("up", (0, 0, 1)))
    cam.matrix_world = look_at(eye, target, up)
    d = cam.data
    d.lens = float(c.get("lens_mm", 50.0))
    dist = (target - eye).length
    d.clip_start = max(dist * 0.005, 0.0005)
    d.clip_end = dist * 60.0
    fs = c.get("fstop")
    if fs:
        d.dof.use_dof = True
        d.dof.aperture_fstop = float(fs)
        d.dof.focus_distance = float(c.get("focus_mm") or dist * 1000.0) / 1000.0
        d.dof.aperture_blades = 9
        d.dof.aperture_rotation = math.radians(10)
    else:
        d.dof.use_dof = False
    return eye, target, up, d.lens


def keyframe(o, f, rotation=True):
    o.keyframe_insert("location", frame=f)
    if rotation:
        if o.rotation_mode != "QUATERNION":
            o.rotation_mode = "QUATERNION"
        o.keyframe_insert("rotation_quaternion", frame=f)
    o.keyframe_insert("scale", frame=f)


def main():
    a = args()
    if not a:
        raise SystemExit("usage: blender -b -P blender_render.py -- scene.json")
    with open(a[0]) as fh:
        scene = json.load(fh)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    objs = import_sources(scene)
    log(f"TIME import {time.time() - T_START:.1f} kept {len(objs)} objects")
    prepare_shading(objs)
    apply_materials(scene, objs)

    homes = {}
    imported = {}
    for spec in scene["objects"]:
        o = objs.get(spec["name"])
        if o is None:
            continue
        homes[spec["name"]] = m34(spec.get("home") or [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])
        imported[spec["name"]] = o.matrix_world.copy()
    # Diagnostic: the importer's matrix against the explicit glTF conversion.
    worst = 0.0
    for spec in scene["objects"]:
        src = scene["sources"][spec["source"]]
        n = spec["name"]
        if n in imported and (src.get("format") or "").lower() in ("glb", "gltf"):
            expect = S_M @ homes[n] @ GLTF_TO_ZUP.inverted()
            got = imported[n]
            for i in range(4):
                for j in range(4):
                    worst = max(worst, abs(expect[i][j] - got[i][j]))
    log(f"CHECK placement importer vs explicit glTF conversion: max deviation {worst:.2e}")

    r = scene["render"]
    sc = render_setup(r)
    film = (scene.get("outputs") or {}).get("kind") == "film"
    mblur = film and bool(r.get("motion_blur", False))
    sc.render.use_motion_blur = mblur
    if film:
        sc.cycles.adaptive_threshold = float(r.get("adaptive_threshold", 0.02))
    studio = Studio(r.get("background", "dark"))
    cam = make_camera()

    frames = scene["frames"]
    # Pass 1: place everything for each frame (keyframed for a film so motion blur works).
    def set_frame(i, fr):
        w = int((fr.get("size") or [r.get("width", 1920)])[0])
        h = int((fr.get("size") or [0, r.get("height", 1080)])[1])
        mats = fr.get("objects") or {}
        for name, o in objs.items():
            m = mats.get(name)
            if m is None:
                o.hide_render = True
            else:
                o.hide_render = False
                delta = m34(m) @ homes[name].inverted()
                o.matrix_world = S_M @ delta @ S_MM @ imported[name]
        used = set()
        for p in fr.get("props") or []:
            po = prop_object(p)
            po.hide_render = False
            po.matrix_world = m34(p["matrix"], 0.001)
            used.add(po)
        for po in PROPS.values():
            if po not in used:
                po.hide_render = True
        eye, target, up, lens = place_camera(cam, fr["camera"], w / max(h, 1))
        rig = studio.place(eye, target, up, lens, w / max(h, 1), **(fr.get("light") or {}))
        return w, h, rig

    if film and mblur:
        sc.frame_start, sc.frame_end = 1, len(frames)
        for i, fr in enumerate(frames):
            f = i + 1
            _, _, rig = set_frame(i, fr)
            for o in list(objs.values()) + list(PROPS.values()) + rig + [cam]:
                keyframe(o, f)
                o.keyframe_insert("hide_render", frame=f)
            for _, lo in studio.lights:
                lo.data.keyframe_insert("energy", frame=f)
                lo.data.keyframe_insert("size", frame=f)
                lo.data.keyframe_insert("size_y", frame=f)
            cam.data.dof.keyframe_insert("focus_distance", frame=f)
        for o in list(bpy.data.objects) + list(bpy.data.lights) + list(bpy.data.cameras):
            ad = getattr(o, "animation_data", None)
            if ad and ad.action:
                try:
                    for fc in ad.action.fcurves:
                        for kp in fc.keyframe_points:
                            kp.interpolation = "LINEAR"
                except Exception:
                    pass
        log(f"TIME keyframes {time.time() - T_START:.1f}")

    for i, fr in enumerate(frames):
        t0 = time.time()
        if film and mblur:
            sc.frame_set(i + 1)
            w = int((fr.get("size") or [r.get("width", 1920)])[0])
            h = int((fr.get("size") or [0, r.get("height", 1080)])[1])
        else:
            w, h, _ = set_frame(i, fr)
        sc.render.resolution_x, sc.render.resolution_y = w, h
        if "samples" in fr:
            sc.cycles.samples = int(fr["samples"])
        out = fr["output"]
        os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
        sc.render.filepath = out
        bpy.ops.render.render(write_still=True)
        log(f"WROTE {out}")
        log(f"TIME frame {i} {time.time() - t0:.2f}")
    log(f"DONE {time.time() - T_START:.1f}")


try:
    main()
except Exception:
    import traceback
    traceback.print_exc()
    sys.stdout.flush()
    os._exit(1)
