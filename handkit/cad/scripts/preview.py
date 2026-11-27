"""Quick studio previews of a HandKit GLB (Blender, background mode).

blender -b -P preview.py -- <in.glb> <out_prefix> [views] [samples]
views: comma list of iso, back, palm, side, top, front, iso2 (default iso,back,palm)
Materials come from the GLB (shell dark matte, pads soft grey, steel, servos black).
"""
import math
import sys

import bpy
from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
src, prefix = argv[0], argv[1]
views = (argv[2] if len(argv) > 2 else "iso,back,palm").split(",")
samples = int(argv[3]) if len(argv) > 3 else 48

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=src)
scene = bpy.context.scene

objs = [o for o in scene.objects if o.type == "MESH"]
for o in objs:
    for p in o.data.polygons:
        p.use_smooth = True
    # Sharp creases stay sharp, round surfaces stay round.
    try:
        mod = o.modifiers.new("smooth", "SMOOTH_BY_ANGLE")
        mod["Input_1"] = math.radians(38)
    except Exception:
        pass
    for slot in o.material_slots:
        m = slot.material
        if m is None or not m.use_nodes:
            continue
        b = m.node_tree.nodes.get("Principled BSDF")
        if b is None:
            continue
        name = m.name.lower()
        if "shell" in name:
            b.inputs["Roughness"].default_value = 0.42
            b.inputs["Coat Weight"].default_value = 0.15
            b.inputs["Coat Roughness"].default_value = 0.35
        if "pad" in name:
            b.inputs["Roughness"].default_value = 0.9
            b.inputs["Sheen Weight"].default_value = 0.3

# Bounds of everything.
lo = Vector((1e9, 1e9, 1e9))
hi = Vector((-1e9, -1e9, -1e9))
for o in objs:
    for c in o.bound_box:
        w = o.matrix_world @ Vector(c)
        lo = Vector(map(min, lo, w))
        hi = Vector(map(max, hi, w))
centre = (lo + hi) / 2
size = (hi - lo).length

# Studio: a soft key, a rim, a fill, a seamless floor-free world gradient.
world = bpy.data.worlds.new("w")
scene.world = world
world.use_nodes = True
bg = world.node_tree.nodes["Background"]
bg.inputs[0].default_value = (0.62, 0.63, 0.65, 1)
bg.inputs[1].default_value = 0.22


def light(name, kind, loc, energy, size_, color=(1, 1, 1)):
    d = bpy.data.lights.new(name, kind)
    d.energy = energy
    d.color = color
    if kind == "AREA":
        d.size = size_
    o = bpy.data.objects.new(name, d)
    scene.collection.objects.link(o)
    o.location = centre + Vector(loc) * size
    dirv = centre - o.location
    o.rotation_euler = dirv.to_track_quat("-Z", "Y").to_euler()
    return o


light("key", "AREA", (1.2, -1.4, 1.6), 60 * size * size, 1.2 * size)
light("rim", "AREA", (-1.6, 1.6, 0.9), 55 * size * size, 0.8 * size, (0.9, 0.95, 1.0))
light("top", "AREA", (0.3, 0.8, 1.8), 35 * size * size, 1.0 * size)
light("fill", "AREA", (-0.6, -1.6, -0.4), 14 * size * size, 1.5 * size)

cam_d = bpy.data.cameras.new("cam")
cam_d.lens = 85
cam = bpy.data.objects.new("cam", cam_d)
scene.collection.objects.link(cam)
scene.camera = cam

scene.render.engine = "CYCLES"
scene.cycles.samples = samples
scene.cycles.use_denoising = True
try:
    prefs = bpy.context.preferences.addons["cycles"].preferences
    prefs.compute_device_type = "METAL"
    prefs.get_devices()
    for dev in prefs.devices:
        dev.use = True
    scene.cycles.device = "GPU"
except Exception:
    pass
scene.render.resolution_x = 1400
scene.render.resolution_y = 1400
scene.render.film_transparent = False
scene.view_settings.view_transform = "AgX"
scene.view_settings.look = "AgX - Medium High Contrast"

# glTF Y up: the hand stands along +Z in Blender after import (Z distal).
dirs = {
    "iso": Vector((1.0, -1.3, 0.55)),
    "iso2": Vector((-1.1, -1.2, 0.7)),
    "back": Vector((0.15, 1.0, 0.25)),
    "palm": Vector((-0.1, -1.0, 0.15)),
    "side": Vector((1.0, 0.05, 0.1)),
    "top": Vector((0.01, 0.02, 1.0)),
    "front": Vector((0.2, -0.3, 1.0)),
}
for v in views:
    d = dirs[v].normalized()
    dist = size * 2.05
    cam.location = centre + d * dist
    cam.rotation_euler = (centre - cam.location).to_track_quat("-Z", "Y").to_euler()
    scene.render.filepath = f"{prefix}_{v}.png"
    bpy.ops.render.render(write_still=True)
    print("wrote", scene.render.filepath)
