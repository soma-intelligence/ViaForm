"""Renders a HandKit simulator episode with the real CAD geometry.

    Blender -b -P handkit/sim/tools/render_episode.py -- EPISODE.json OUT_DIR [slowdown]

Writes OUT_DIR/frame_####.png at 25 fps. Frames are picked by time: video frame k shows the
recorded frame nearest to t0 + k / (25 * slowdown), so slowdown 4 (default) is 4x slow motion
whatever the recording rate (100 Hz or more).

Episode format (docs/handkit/sim/episodes/*.json):
  link_names  CAD link names (link frame = CAD link frame, docs/handkit/cad/assembly.json)
  frames[]    t (s), links [[x,y,z,qw,qx,qy,qz]] world pose per link (m, world Z up),
              ball [7], contact bool, hand_q_deg [22]
  ball        {kind: tennis | foam, radius m}
  static[]    {name, shape: box, size [x,y,z] full extents m, pose [7], material:
              aluminium | steel | wood | black}
  camera      optional {eye [3], target [3], lens_mm}
  label       optional caption

Each link is an empty carrying that link's visual STLs (docs/handkit/sim/cad_model/visual,
decimated CAD parts in the link frame) and the bought-in parts cached from the CAD export
(docs/handkit/sim/cad_compare/bought_in: servos, carrier board). Each STL is loaded once and
the empties are moved per frame. Links with no geometry are skipped.

EEVEE, 1280x720, 16 samples; HK_ENGINE=WORKBENCH for a fast draft, HK_SAMPLES=n to change
the sample count.

A 20 frame dummy episode (fingers closing from home to power_grasp, a ball passing, a 2020
extrusion stand) for testing the pipeline without the simulator, plain python3 is enough:

    python3 handkit/sim/tools/render_episode.py --make-dummy OUT.json
"""
import math
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hk_scene as hk  # noqa: E402


def make_dummy(out, n=20, rate=100.0):
    import json
    names, home, _ = hk.assembly_link_poses("home")
    _, grasp, _ = hk.assembly_link_poses("power_grasp")
    a = hk.load_json(hk.ASSEMBLY)
    joints = hk.joint_order()
    q1 = a["poses_deg"]["power_grasp"]
    # Hand frame to world: hand +Z distal points up, palm (-Y) faces the thrower at -Y,
    # wrist pin 0.95 m above the floor.
    world = [0.0, 0.0, 0.95, 1.0, 0.0, 0.0, 0.0]
    ball0, ball1 = [0.02, -1.4, 1.28], [0.0, -0.075, 1.03]
    frames = []
    for i in range(n):
        u = i / (n - 1)
        s = u * u * (3 - 2 * u)
        bu = min(1.0, u * 1.15)
        b = [x + bu * (y - x) for x, y in zip(ball0, ball1)]
        b[2] += 0.12 * bu * (1 - bu)
        ang = 40.0 * u
        frames.append({
            "t": round(i / rate, 6),
            "links": [[round(v, 9) for v in hk.pose_compose(world, hk.pose_lerp(home[ln], grasp[ln], s))] for ln in names],
            "ball": b + [math.cos(math.radians(ang) / 2), math.sin(math.radians(ang) / 2), 0.0, 0.0],
            "contact": bu >= 1.0,
            "hand_q_deg": [round(s * q1.get(j, 0.0), 4) for j in joints],
        })
    elbow_z = 0.95 - 0.332
    doc = {
        "format": "handkit-sim episode v2 (CAD link frames)",
        "note": "dummy episode for the render pipeline: link poses interpolated from the CAD home to power_grasp poses, not simulated",
        "link_names": names,
        "frames": frames,
        "ball": {"kind": "tennis", "radius": 0.0335},
        "static": [
            {"name": "board", "shape": "box", "size": [0.40, 0.40, 0.018], "pose": [0, 0, 0.009, 1, 0, 0, 0], "material": "wood"},
            {"name": "base_plate", "shape": "box", "size": [0.16, 0.16, 0.008], "pose": [0, 0, 0.022, 1, 0, 0, 0], "material": "steel"},
            {"name": "stand_post", "shape": "box", "size": [0.02, 0.02, elbow_z - 0.026 - 0.012],
             "pose": [0, 0, 0.026 + (elbow_z - 0.026 - 0.012) / 2, 1, 0, 0, 0], "material": "aluminium"},
            {"name": "clamp", "shape": "box", "size": [0.12, 0.085, 0.04], "pose": [0, 0, elbow_z + 0.008, 1, 0, 0, 0], "material": "black"},
        ],
        "label": "dummy: home to power grasp (pipeline test)",
    }
    with open(out, "w") as f:
        json.dump(doc, f, indent=1)
    print(f"wrote {out}: {n} frames, {len(names)} links")


if "--make-dummy" in sys.argv:
    make_dummy(sys.argv[sys.argv.index("--make-dummy") + 1])
    sys.exit(0)

import bmesh  # noqa: E402
import bpy  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402

argv = sys.argv[sys.argv.index("--") + 1:]
ep_path, out_dir = argv[0], argv[1]
slowdown = float(argv[2]) if len(argv) > 2 else 4.0
engine = os.environ.get("HK_ENGINE", "EEVEE").upper()
samples = int(os.environ.get("HK_SAMPLES", "16"))
FPS = 25.0
t_start = time.time()

ep = hk.load_json(ep_path)
if "geoms" in ep or "static" not in ep and "ball" not in ep:
    sys.exit(f"{ep_path}: old episode format (phys geoms, SPEC link frames); re-run the simulator to write CAD link frames")
frames = ep["frames"]
names = ep["link_names"]
os.makedirs(out_dir, exist_ok=True)

scene = hk.reset_scene()
hk.setup_render(scene, engine, res=(1280, 720), samples=samples)
coll = scene.collection

rigs, skipped, n_meshes = hk.build_link_rigs(names, coll)
print(f"hand: {n_meshes} meshes on {len(rigs)} links; skipped (no geometry): {skipped}")
rig_idx = [(names.index(ln), e) for ln, e in rigs.items()]

# Ball: UV sphere plus, for tennis, the seam as a thin tube so the spin reads.
ball_info = ep.get("ball", {"kind": "tennis", "radius": 0.0335})
kind = ball_info.get("kind", "tennis").lower()
r = float(ball_info.get("radius", 0.0335))
bm = bmesh.new()
bmesh.ops.create_uvsphere(bm, u_segments=48, v_segments=24, radius=r)
me = bpy.data.meshes.new("ball")
bm.to_mesh(me)
bm.free()
for p in me.polygons:
    p.use_smooth = True
ball = bpy.data.objects.new("ball", me)
coll.objects.link(ball)
hk.set_material(ball, "foam" if kind == "foam" else "tennis")
if kind != "foam":
    cu = bpy.data.curves.new("seam", "CURVE")
    cu.dimensions = "3D"
    cu.bevel_depth = r * 0.045
    sp = cu.splines.new("POLY")
    n_seam = 160
    sp.points.add(n_seam)
    for i in range(n_seam + 1):
        t = 2 * math.pi * i / n_seam
        v = Vector((math.cos(t) + 0.33 * math.cos(3 * t), math.sin(t) - 0.33 * math.sin(3 * t), 0.95 * math.sin(2 * t)))
        v = v.normalized() * r * 1.004
        sp.points[i].co = (v.x, v.y, v.z, 1.0)
    seam = bpy.data.objects.new("seam", cu)
    coll.objects.link(seam)
    seam.data.materials.append(hk.material("tennis_seam"))
    seam.parent = ball

# Static boxes and the floor.
floor_z = 0.0
for s in ep.get("static", []):
    if s.get("shape", "box") != "box":
        print(f"static {s.get('name')}: shape {s.get('shape')} not drawn")
        continue
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    me = bpy.data.meshes.new(s["name"])
    bm.to_mesh(me)
    bm.free()
    o = bpy.data.objects.new("static:" + s["name"], me)
    coll.objects.link(o)
    hk.set_material(o, s.get("material", "aluminium"))
    o.matrix_world = hk.mat7(s["pose"]) @ Matrix.Diagonal((*s["size"], 1.0))
    floor_z = min(floor_z, s["pose"][2] - 0.5 * max(s["size"]))
bpy.ops.mesh.primitive_plane_add(size=80.0, location=(0, 0, min(floor_z, 0.0)))
floor = bpy.context.active_object
floor.name = "floor"
hk.set_material(floor, "floor")

# Video frames: pick recorded frames by time.
t0, t1 = frames[0]["t"], frames[-1]["t"]
n_out = int(math.floor((t1 - t0) * FPS * slowdown + 1e-9)) + 1
times = [f["t"] for f in frames]
picks = []
j = 0
for k in range(n_out):
    t = t0 + k / (FPS * slowdown)
    while j + 1 < len(times) and abs(times[j + 1] - t) <= abs(times[j] - t):
        j += 1
    picks.append(j)
rate = (len(times) - 1) / (t1 - t0) if t1 > t0 else 0.0
print(f"{len(frames)} recorded frames ({rate:.0f} Hz, {t1 - t0:.3f} s) -> {n_out} video frames at {FPS:.0f} fps, {slowdown:g}x slow motion")


def palm_pos(f):
    for ln in ("palm", "wrist_cross", "forearm"):
        if ln in names:
            return Vector(f["links"][names.index(ln)][:3])
    return Vector(f["links"][0][:3])


# Camera: episode camera, else a 3/4 view of the hand from the thrower side (the side the
# ball comes from), framed on the hand at the middle of the episode.
cam_spec = ep.get("camera") or {}
cam = hk.add_camera(scene, float(cam_spec.get("lens_mm", 35.0)))
mid = frames[len(frames) // 2]
for i, e in rig_idx:
    e.matrix_world = hk.mat7(mid["links"][i])
bpy.context.view_layer.update()
hand_objs = [o for o in coll.objects if o.type == "MESH" and o.parent is not None and o.parent.name != "link:forearm"]
lo, hi, corners = hk.bbox_world(hand_objs or [o for o in coll.objects if o.type == "MESH" and o.parent is not None])
hand_c = (lo + hi) / 2
to_ball = Vector(frames[0]["ball"][:3]) - palm_pos(frames[0])
to_ball.z = 0.0
if to_ball.length < 1e-3:
    to_ball = Vector((0, -1, 0))
to_ball.normalize()
side = to_ball.cross(Vector((0, 0, 1)))
default_dir = (to_ball * math.cos(math.radians(40)) + side * math.sin(math.radians(40))).normalized()
default_dir = (default_dir + Vector((0, 0, 0.30))).normalized()
if "eye" in cam_spec and "target" in cam_spec:
    eye, target = Vector(cam_spec["eye"]), Vector(cam_spec["target"])
    hk.look_at(cam, eye, target)
    key_dir = (eye - target).normalized()
else:
    target = hand_c - Vector((0, 0, 0.05))
    dist = hk.fit_distance(corners, target, default_dir, cam.data.lens, 1280 / 720, margin=2.0)
    hk.look_at(cam, target + default_dir * dist, target)
    key_dir = default_dir
if engine == "EEVEE":
    hk.add_lights(scene, target, key_dir, dist=2.5)

label = ep.get("label", "")
caption = hk.add_caption(scene, cam, "", "tl", 0.024, "caption")
tag = hk.add_caption(scene, cam, "", "tr", 0.024, "contact")

t_render = 0.0
for k, fi in enumerate(picks):
    f = frames[fi]
    for i, e in rig_idx:
        e.matrix_world = hk.mat7(f["links"][i])
    ball.matrix_world = hk.mat7(f["ball"])
    caption.data.body = f"t = {f['t'] - t0:6.3f} s   ({slowdown:g}x slow)" + (f"   {label}" if label else "")
    tag.data.body = "contact" if f.get("contact") else ""
    scene.render.filepath = os.path.join(out_dir, f"frame_{k + 1:04d}.png")
    t = time.time()
    bpy.ops.render.render(write_still=True)
    t_render += time.time() - t
print(f"RENDERED {n_out} frames to {out_dir}: {t_render / max(1, n_out):.2f} s per frame, total {time.time() - t_start:.0f} s")
