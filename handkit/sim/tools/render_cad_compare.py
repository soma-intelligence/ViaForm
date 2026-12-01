"""Side by side render of the CAD export and the simulator geometry, same camera.

    Blender -b -P handkit/sim/tools/render_cad_compare.py -- SIM_POSE.json OUT.png [pose]

pose is home (default) or power_grasp. Left: the CAD export docs/handkit/cad/assembly_<pose>.obj
(mm in the hand frame, scaled by 0.001). Right: the simulator geometry, the visual STLs of
docs/handkit/sim/cad_model/visual/ placed per link from SIM_POSE.json (episode format, one
frame, link poses in the hand frame) plus the bought-in parts cached in
docs/handkit/sim/cad_compare/bought_in/. Writes:

    OUT.png          CAD export | Simulator, 3/4 palmar view of the whole assembly
    OUT_overlay.png  both geometries in one grey, CAD drives green+blue and the sim drives red:
                     grey where they coincide, red where only the CAD is, cyan where only
                     the sim is; whole assembly | hand close-up

and prints the silhouette mismatch (pixels covered by one side only / pixels covered by either).

The bought-in cache (servos, carrier board, which the CAD has only in the export) is written
by a home run when missing, or always with HK_REBUILD_BOUGHT_IN=1.

Test pose files without the simulator (plain python3 is enough):

    python3 handkit/sim/tools/render_cad_compare.py --make-test home OUT.json
    python3 handkit/sim/tools/render_cad_compare.py --make-test power_grasp OUT.json
"""
import json
import os
import shutil
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hk_scene as hk  # noqa: E402


def make_test(pose, out):
    names, poses, worst = hk.assembly_link_poses(pose)
    q = hk.load_json(hk.ASSEMBLY)["poses_deg"].get(pose, {})
    doc = {
        "format": "handkit-sim episode v2 (CAD link frames)",
        "note": f"test pose built from docs/handkit/cad/assembly.json, pose {pose}; link poses in the hand frame",
        "link_names": names,
        "frames": [{
            "t": 0.0,
            "links": [[round(v, 9) for v in poses[n]] for n in names],
            "ball": [0.0, -0.5, 0.0, 1.0, 0.0, 0.0, 0.0],
            "contact": False,
            "hand_q_deg": [float(q.get(j, 0.0)) for j in hk.joint_order()],
        }],
        "ball": {"kind": "tennis", "radius": 0.0335},
        "static": [],
        "label": f"CAD pose {pose}",
    }
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    with open(out, "w") as f:
        json.dump(doc, f, indent=1)
    print(f"wrote {out}: {len(names)} links, occurrence disagreement {worst:.2e}")


if "--make-test" in sys.argv:
    i = sys.argv.index("--make-test")
    make_test(sys.argv[i + 1], sys.argv[i + 2])
    sys.exit(0)

import bmesh  # noqa: E402
import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402

argv = sys.argv[sys.argv.index("--") + 1:]
sim_path, out_png = argv[0], argv[1]
pose = argv[2] if len(argv) > 2 else "home"
half = (960, 720)
t_start = time.time()

ep = hk.load_json(sim_path)
frame = ep["frames"][0]
scene = hk.reset_scene()
hk.setup_render(scene, "WORKBENCH", res=half)
cad_coll = bpy.data.collections.new("cad")
sim_coll = bpy.data.collections.new("sim")
scene.collection.children.link(cad_coll)
scene.collection.children.link(sim_coll)

# --- simulator side
rigs, skipped, n_sim = hk.build_link_rigs(ep["link_names"], sim_coll)
for i, ln in enumerate(ep["link_names"]):
    if ln in rigs:
        rigs[ln].matrix_world = hk.mat7(frame["links"][i])
bpy.context.view_layer.update()
print(f"sim: {n_sim} meshes on {len(rigs)} links, skipped {skipped}")

# --- CAD export
obj_path = os.path.join(hk.CAD_DIR, f"assembly_{pose}.obj")
t0 = time.time()
before = set(bpy.data.objects)
bpy.ops.wm.obj_import(filepath=obj_path, forward_axis="Y", up_axis="Z", global_scale=0.001, validate_meshes=False)
cad_objs = [o for o in bpy.data.objects if o not in before]
parts = hk.part_table()
for o in cad_objs:
    hk.move_to(o, cad_coll)
    base = o.name.split(".")[0]
    key = base.rsplit("_", 1)[0] if base.startswith("spool_") else base
    info = parts.get(key, {})
    hk.set_material(o, hk.part_style(base, info.get("material", ""), info.get("look", "")))
    o.name = "cad:" + base
print(f"cad: imported {len(cad_objs)} objects from {os.path.basename(obj_path)} in {time.time() - t0:.0f} s")


def build_bought_in_cache():
    """Servos and carrier board from the CAD export, decimated, in their link frame (m)."""
    a = hk.load_json(hk.ASSEMBLY)
    names = set(a.get("bought_in_previews", []))
    frames = {l["name"]: l["frame_at_home_hand_m"] for l in a["links"]}
    os.makedirs(hk.BOUGHT_IN_DIR, exist_ok=True)
    meta = {
        "source": f"docs/handkit/cad/assembly_{pose}.obj",
        "link_rule": "centroid in the hand frame proximal of the wrist pin (z < 0) -> forearm, else palm; "
                     "all of them sit at z < -60 mm and do not move between the home and power_grasp exports",
        "objects": {},
    }
    for o in cad_objs:
        base = o.name.split(":", 1)[1]
        if base not in names:
            continue
        mw = o.matrix_world
        c = sum((mw @ v.co for v in o.data.vertices), Vector()) / max(1, len(o.data.vertices))
        link = "forearm" if c.z < 0 else "palm"
        f = frames[link]
        fm = Matrix([list(r) + [t] for r, t in zip(f["rotation"], f["origin"])] + [[0, 0, 0, 1]])
        me = o.data.copy()
        me.transform(fm.inverted() @ mw)
        # the export repeats vertices per face: weld (1 micron) before decimating
        bm = bmesh.new()
        bm.from_mesh(me)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-6)
        bm.to_mesh(me)
        bm.free()
        tmp = bpy.data.objects.new("tmp_" + base, me)
        scene.collection.objects.link(tmp)
        tris = sum(len(p.vertices) - 2 for p in me.polygons)
        target = 300 if base == "carrier_board" else 5000
        for s in bpy.context.selected_objects:
            s.select_set(False)
        tmp.select_set(True)
        bpy.context.view_layer.objects.active = tmp
        if tris > target:
            mod = tmp.modifiers.new("dec", "DECIMATE")
            mod.ratio = target / tris
            with bpy.context.temp_override(object=tmp, active_object=tmp, selected_objects=[tmp]):
                bpy.ops.object.modifier_apply(modifier="dec")
        tris = sum(len(p.vertices) - 2 for p in tmp.data.polygons)
        bpy.ops.wm.stl_export(filepath=os.path.join(hk.BOUGHT_IN_DIR, base + ".stl"), export_selected_objects=True,
                              apply_modifiers=True, forward_axis="Y", up_axis="Z", global_scale=1.0)
        bpy.data.objects.remove(tmp)
        bpy.data.meshes.remove(me)
        meta["objects"][base] = {"link": link, "style": hk.part_style(base), "centroid_hand_mm": [round(1000 * v, 2) for v in c],
                                 "triangles_cached": tris}
    with open(os.path.join(hk.BOUGHT_IN_DIR, "bought_in.json"), "w") as fh:
        json.dump(meta, fh, indent=1)
    print(f"bought-in cache: {len(meta['objects'])} objects -> {hk.BOUGHT_IN_DIR}")


if pose == "home" and (os.environ.get("HK_REBUILD_BOUGHT_IN") or not os.path.exists(os.path.join(hk.BOUGHT_IN_DIR, "bought_in.json"))):
    build_bought_in_cache()
    # reload the sim side so it carries the bought-in parts too
    for o in list(sim_coll.objects):
        bpy.data.objects.remove(o)
    rigs, skipped, n_sim = hk.build_link_rigs(ep["link_names"], sim_coll)
    for i, ln in enumerate(ep["link_names"]):
        if ln in rigs:
            rigs[ln].matrix_world = hk.mat7(frame["links"][i])
    bpy.context.view_layer.update()
    print(f"sim (with bought-in): {n_sim} meshes")

# --- cameras: whole assembly and hand close-up, 3/4 palmar radial view, distal to the right
cam = hk.add_camera(scene, lens_mm=50.0)
sim_meshes = [o for o in sim_coll.objects if o.type == "MESH"]
hand_meshes = [o for o in sim_meshes if o.parent is not None and o.parent.name not in ("link:forearm",)]
view_dir = Vector((0.55, -1.0, 0.18)).normalized()
right_hint = Vector((0.0, 0.0, 1.0))
aspect = half[0] / half[1]
views = {}
for vname, objs, margin in (("full", sim_meshes, 1.08), ("hand", hand_meshes, 1.12)):
    lo, hi, corners = hk.bbox_world(objs)
    target = (lo + hi) / 2
    dist = hk.fit_distance(corners, target, view_dir, cam.data.lens, aspect, margin, right_hint=right_hint)
    views[vname] = (target, dist)

cad_label = hk.add_caption(scene, cam, f"CAD export (assembly_{pose}.obj)", "tl", 0.03, "cap_cad")
sim_label = hk.add_caption(scene, cam, "Simulator (phys model geometry)", "tl", 0.03, "cap_sim")
ovl_label = hk.add_caption(scene, cam, "red: CAD only   cyan: sim only   grey: both", "tl", 0.026, "cap_ovl")
pose_label = hk.add_caption(scene, cam, f"pose {pose}", "bl", 0.024, "cap_pose")
tmpdir = tempfile.mkdtemp(prefix="hk_cmp_")


def render(name, view, show_cad, show_sim, label, single):
    target, dist = views[view]
    hk.place_camera(cam, target, view_dir, dist, right_hint)
    cad_coll.hide_render = not show_cad
    sim_coll.hide_render = not show_sim
    for lab in (cad_label, sim_label, ovl_label):
        lab.hide_render = lab is not label
    sh = scene.display.shading
    sh.color_type = "SINGLE" if single else "MATERIAL"
    sh.single_color = (0.55, 0.55, 0.55)
    scene.render.filepath = os.path.join(tmpdir, name + ".png")
    t0 = time.time()
    bpy.ops.render.render(write_still=True)
    print(f"render {name}: {time.time() - t0:.1f} s")
    img = bpy.data.images.load(scene.render.filepath)
    w, h = img.size
    px = np.empty(w * h * 4, dtype=np.float32)
    img.pixels.foreach_get(px)
    bpy.data.images.remove(img)
    return px.reshape(h, w, 4)[:, :, :3]


def save(rgb, path):
    h, w, _ = rgb.shape
    img = bpy.data.images.new(os.path.basename(path), w, h, alpha=False)
    rgba = np.concatenate([np.clip(rgb, 0, 1), np.ones((h, w, 1), np.float32)], axis=2)
    img.pixels.foreach_set(rgba.astype(np.float32).ravel())
    img.filepath_raw = path
    img.file_format = "PNG"
    img.save()
    bpy.data.images.remove(img)
    print(f"wrote {path}")


def divider(h):
    return np.full((h, 4, 3), 0.25, np.float32)


left = render("cad_full", "full", True, False, cad_label, False)
right = render("sim_full", "full", False, True, sim_label, False)
save(np.concatenate([left, divider(half[1]), right], axis=1), out_png)

stats = {}
tiles = []
for view in ("full", "hand"):
    c = render(f"cad_{view}_g", view, True, False, ovl_label, True)
    s = render(f"sim_{view}_g", view, False, True, ovl_label, True)
    bg = c[2, half[0] // 2]  # top centre pixel is background in both
    mc = np.abs(c - bg).max(axis=2) > 0.03
    ms = np.abs(s - bg).max(axis=2) > 0.03
    union = (mc | ms).sum()
    stats[view] = {"cad_only_px": int((mc & ~ms).sum()), "sim_only_px": int((ms & ~mc).sum()), "union_px": int(union),
                   "mismatch": round(float((mc ^ ms).sum()) / max(1, union), 4)}
    lc = c.mean(axis=2)
    ls = s.mean(axis=2)
    tiles.append(np.stack([ls, lc, lc], axis=2))
save(np.concatenate([tiles[0], divider(half[1]), tiles[1]], axis=1), os.path.splitext(out_png)[0] + "_overlay.png")
print("SILHOUETTE " + json.dumps(stats))
shutil.rmtree(tmpdir, ignore_errors=True)
print(f"total {time.time() - t_start:.0f} s")
