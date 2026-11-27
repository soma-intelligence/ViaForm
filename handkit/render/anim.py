"""HandKit ball catch, rendered from a recorded sim episode with the CAD hand.

blender -b -P handkit/render/anim.py -- EPISODE.json OUT_DIR [QUALITY] [SLOWDOWN]
  QUALITY final (1920 x 1080, 64 spp) | preview (640 x 360, every 6th frame, 16 spp)

The hand is posed from the episode's hand_q_deg (SPEC joint order) through the CAD kinematics,
placed in the world by the wrist link pose, so the CAD geometry moves exactly as the sim hand.
The ball is placed by its world pose. The arm is drawn as smooth graphite tubes between the
sim arm joints (it is not part of the HandKit CAD). Camera, lights and backdrop ride on one rig
that follows the hand; motion blur comes from per-frame keys.
"""
import math
import os
import sys

import bpy
from mathutils import Matrix, Quaternion, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hk_common as hk  # noqa: E402

A = hk.args()
EP = A[0] if A else os.path.join(hk.SIM, "episodes", "tennis_catch.json")
OUT = A[1] if len(A) > 1 else "/tmp/hk_frames"
QUALITY = A[2] if len(A) > 2 else "final"
SLOW = float(A[3]) if len(A) > 3 else 10.0
FPS = 30
HOLD_S = 2.0  # seconds held on the last pose (slow camera drift)

ep = hk.load_json(EP)
frames = ep["frames"]
names = ep["link_names"]
# Episode v1: a sim arm carries the hand (hand_link_names, ball as a link).
# Episode v2 (handkit-sim episode v2): links are the CAD link frames in the world, the forearm
# sits on a bench stand ("static" boxes) and the ball has its own pose per frame.
V2 = "hand_link_names" not in ep
if V2:
    FI = names.index("forearm")
else:
    hnames = ep["hand_link_names"]
    WI = names.index("wrist_link")
    HWI = hnames.index("wrist_link")
    BI = names.index("ball")


def mat7(p):
    return Matrix.Translation(Vector(p[:3])) @ Quaternion((p[3], p[4], p[5], p[6])).to_matrix().to_4x4()


def interp7(a, b, u):
    pa, pb = Vector(a[:3]), Vector(b[:3])
    qa = Quaternion((a[3], a[4], a[5], a[6]))
    qb = Quaternion((b[3], b[4], b[5], b[6]))
    if qa.dot(qb) < 0:
        qb = -qb
    p = pa.lerp(pb, u)
    q = qa.slerp(qb, u)
    return Matrix.Translation(p) @ q.to_matrix().to_4x4()


def sample(t):
    """Interpolated state at episode time t (s)."""
    t0 = frames[0]["t"]
    dt = frames[1]["t"] - t0
    x = min(max((t - t0) / dt, 0.0), len(frames) - 1.000001)
    i = int(x)
    u = x - i
    a, b = frames[i], frames[min(i + 1, len(frames) - 1)]
    q = [qa + (qb - qa) * u for qa, qb in zip(a["hand_q_deg"], b["hand_q_deg"])]
    if V2:
        W = interp7(a["links"][FI], b["links"][FI], u) @ hk.fk_home()["forearm"].inverted()
        ball = interp7(a["ball"], b["ball"], u)
        arm = []
    else:
        W = interp7(a["links"][WI], b["links"][WI], u) @ interp7(a["hand_links"][HWI], b["hand_links"][HWI], u).inverted()
        ball = interp7(a["links"][BI], b["links"][BI], u)
        arm = [interp7(a["links"][k], b["links"][k], u) for k in range(len(names))]
    return dict(q=dict(zip(hk.SPEC_JOINT_ORDER, q)), W=W, ball=ball, arm=arm, contact=a["contact"])


hk.reset()
objs = hk.import_hand()
hk.add_pins(objs)
hk.smooth_normals(objs)
mats = hk.apply_materials(objs)
sc = bpy.context.scene

if V2:
    ball_r = ep["ball"]["radius"]
else:
    ball_r = next(g["shape"]["radius"] for g in ep["geoms"] if g["shape"]["type"] == "sphere")
if ep["dr"]["ball"] == "Tennis":
    ball = hk.ball("prop_ball", ball_r, hk.mat_tennis(), hk.mat_simple("prop_seam", (0.85, 0.85, 0.8), 0.6))
else:
    ball = hk.ball("prop_ball", ball_r, hk.mat_simple("prop_foam", (0.85, 0.36, 0.12), 0.9))

# Arm tubes (unit length along Z, scaled per frame), graphite like the shells.
arm_mat = hk.mat_simple("HK arm", (0.012, 0.0125, 0.014), 0.72)
chain = [] if V2 else [n for n in ("pedestal", "arm_yaw_link", "arm_shoulder_link", "arm_elbow_link",
                                     "arm_wrist_roll_link") if n in names]
radii = [0.040, 0.036, 0.031, 0.027, 0.024]
tubes = []
for k in range(len(chain)):
    bpy.ops.mesh.primitive_cylinder_add(vertices=48, radius=1.0, depth=1.0)
    o = bpy.context.active_object
    o.name = f"arm_tube_{k}"
    bpy.ops.object.shade_smooth()
    o.data.materials.append(arm_mat)
    o.rotation_mode = "QUATERNION"
    tubes.append(o)
joints = []
for k in range(len(chain) + 1 if chain else 0):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=48, ring_count=24, radius=1.0)
    o = bpy.context.active_object
    o.name = f"arm_joint_{k}"
    bpy.ops.object.shade_smooth()
    o.data.materials.append(arm_mat)
    joints.append(o)


# v2 bench stand: the episode's static boxes (table, base plate, foot, 2020 post, straps).
STATIC_MATS = {
    "wood": hk.mat_simple("HK bench wood", (0.20, 0.13, 0.08), 0.55),
    "aluminium": hk.mat_simple("HK bench alu", (0.55, 0.56, 0.57), 0.32, metallic=1.0),
    "black": hk.mat_simple("HK bench black", (0.012, 0.012, 0.013), 0.6),
    "steel": hk.mat_simple("HK bench steel", (0.45, 0.45, 0.46), 0.28, metallic=1.0),
}
for st in (ep.get("static") or []) if V2 else []:
    if st.get("shape") != "box":
        continue
    bpy.ops.mesh.primitive_cube_add(size=1.0)
    o = bpy.context.active_object
    o.name = "bench_" + st["name"]
    sx, sy, sz = st["size"]
    o.matrix_world = mat7(st["pose"]) @ Matrix.Diagonal((sx, sy, sz, 1))
    bev = o.modifiers.new("bevel", "BEVEL")
    bev.width = min(0.0015, min(st["size"]) * 0.2)
    bev.segments = 3
    o.data.materials.append(STATIC_MATS.get(st.get("material"), STATIC_MATS["black"]))


def place_arm(s):
    if not chain:
        return
    pts = [s["arm"][names.index(n)].translation for n in chain]
    # Last tube reaches the elbow end of the HandKit forearm.
    elbow_end = s["W"] @ Vector((0, 0, -0.255))
    pts = [Vector((pts[0].x, pts[0].y, 0.0))] + pts[1:] + [elbow_end]
    for k, o in enumerate(tubes):
        a, b = pts[k], pts[k + 1]
        d = b - a
        L = max(d.length, 1e-4)
        r = radii[k] if k < len(radii) else 0.03
        rot = Vector((0, 0, 1)).rotation_difference(d.normalized())
        o.matrix_world = Matrix.Translation((a + b) / 2) @ rot.to_matrix().to_4x4() @ Matrix.Diagonal((r, r, L, 1))
    for k, o in enumerate(joints):
        p = pts[min(k, len(pts) - 1)]
        r = radii[min(k, len(radii) - 1)] * 1.12
        o.matrix_world = Matrix.Translation(p) @ Matrix.Diagonal((r, r, r, 1))


# Camera rig: lights and backdrop are children, so the look stays fixed as the rig moves.
rig = bpy.data.objects.new("rig", None)
sc.collection.objects.link(rig)
cam = hk.camera("cam", Vector((0, -1, 0)), Vector((0, 0, 0)), lens=50, fstop=2.8)
cam.parent = rig
view = Vector((0, -1, 0))  # rig local: camera on -Y looking +Y, Z up
cam.matrix_parent_inverse = Matrix.Identity(4)
cam.matrix_basis = Matrix.Translation(Vector((0, -1.0, 0))) @ Matrix.Rotation(math.radians(90), 4, "X")
for L in hk.studio_lights(Vector((0, 0, 0)), Vector((0, -1, 0)), scale=0.75, key=1.1, rim=1.6):
    L.parent = rig
bd = hk.backdrop(Vector((0, 0.15, 0.12)), Vector((0, -1, 0)), 1.4, 4.2, (0.20, 0.197, 0.19), (0.022, 0.022, 0.025))
bd.parent = rig
hk.world_dim(0.025)

t_rec = frames[-1]["t"]
t_contact = ep["outcome"].get("t_contact", t_rec * 0.3)
# Play to the settled hold; later the sim arm swings the hand away (not part of the catch).
t_end = min(t_rec, t_contact + 0.45)
n_play = int(round(t_end * SLOW * FPS))
n_hold = int(round(HOLD_S * FPS))
N = n_play + n_hold

# Smoothed hand path for the camera target (moving average over 0.12 s of episode time).
def hand_pos(t):
    s = sample(t)
    return s["W"] @ Vector((0, -0.01, 0.07))


def smooth_target(t):
    acc = Vector((0, 0, 0))
    k = 0
    for j in range(-6, 7):
        acc += hand_pos(min(max(t + j * 0.02, 0.0), t_end))
        k += 1
    return acc / k


def ease(x):
    x = min(max(x, 0.0), 1.0)
    return x * x * (3 - 2 * x)


res = (1920, 1080) if QUALITY == "final" else (640, 360)
spp = 64 if QUALITY == "final" else 16
hk.render_setup(res, spp, motion_blur=True)
sc.render.motion_blur_shutter = 0.5
sc.cycles.adaptive_threshold = 0.02
sc.render.fps = FPS
sc.frame_start, sc.frame_end = 1, N

az0, az1 = math.radians(-62), math.radians(-38)
for f in range(1, N + 1):
    sc.frame_set(f)
    tv = (f - 1) / FPS
    te = min(tv / SLOW, t_end)
    s = sample(te)
    hk.set_pose(objs, s["q"], world=s["W"])
    ball.matrix_world = s["ball"]
    place_arm(s)
    # Same geometry checks as the stills: no floating hand part on any frame, pins in their
    # joints on the first, middle and last frames. The ball flies free, so it is not checked.
    try:
        bpy.context.view_layer.update()
        if f in (1, N // 2, N) or f % 30 == 0:
            hk.check_contacts(list(objs.values()), label=f"frame {f}")
        if f in (1, N // 2, N):
            hk.check_pins(objs, label=f"frame {f}")
    except hk.CheckFailed as e:
        print(f"CHECK FAILED {e}", flush=True)
        os._exit(1)
    # Camera: starts wider, pushes in to the catch, then drifts around the held ball.
    u = ease(te / max(t_contact + 0.15, 1e-3))
    hold = max(0.0, tv - n_play / FPS) / HOLD_S
    dist = 1.25 - 0.47 * u - 0.06 * ease(hold)
    az = az0 + (az1 - az0) * ease(te / t_end) + math.radians(10) * ease(hold)
    el = math.radians(10 - 4 * u)
    tgt = smooth_target(te)
    # Before the catch, frame a little toward the incoming ball.
    bpos = s["ball"].translation
    lead = (1 - u) * 0.18
    tgt = tgt + (bpos - tgt).normalized() * lead if (bpos - tgt).length > 0.05 else tgt
    camdir = Vector((math.cos(el) * math.sin(-az), -math.cos(el) * math.cos(az), math.sin(el)))
    loc = tgt + camdir.normalized() * dist
    fwd = (tgt - loc).normalized()
    right = fwd.cross(Vector((0, 0, 1))).normalized()
    up = right.cross(fwd)
    # rig local -Y is toward the camera: set the columns so local Y = fwd.
    R = Matrix((right, fwd, up)).transposed().to_4x4()
    rig.matrix_world = Matrix.Translation(tgt) @ R
    cam.matrix_basis = Matrix.Translation(Vector((0, -dist, 0))) @ Matrix.Rotation(math.radians(90), 4, "X")
    cam.data.dof.focus_distance = dist
    keyed = list(objs.values()) + [ball, rig, cam] + tubes + joints
    for o in keyed:
        o.keyframe_insert("location")
        o.keyframe_insert("rotation_euler" if o.rotation_mode != "QUATERNION" else "rotation_quaternion")
        o.keyframe_insert("scale")
    cam.data.dof.keyframe_insert("focus_distance")

# Linear interpolation so motion blur follows the samples.
for o in bpy.data.objects:
    ad = o.animation_data
    if ad and ad.action:
        try:
            for fc in ad.action.fcurves:
                for kp in fc.keyframe_points:
                    kp.interpolation = "LINEAR"
        except Exception:
            pass

os.makedirs(OUT, exist_ok=True)
sc.render.filepath = os.path.join(OUT, "frame_")
step = 6 if QUALITY == "preview" else 1
sc.frame_step = step
print("FRAMES", N, "play", n_play, "hold", n_hold, flush=True)
bpy.ops.render.render(animation=True)
print("DONE", flush=True)
