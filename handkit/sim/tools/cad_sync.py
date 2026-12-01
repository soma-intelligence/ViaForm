#!/usr/bin/env python3
"""cad_sync: turn the HandKit CAD exports into simulation geometry.

    python3 handkit/sim/tools/cad_sync.py [--force] [--parts a,b] [--workers N] [--no-render]

Reads docs/handkit/cad/assembly.json and docs/handkit/cad/parts/*.stl and writes, in
docs/handkit/sim/cad_model/ (everything in the link frame of the part's link, metres):

  visual/<part>.stl   decimated binary STL for rendering (copies of a part merged)
  collision.json      approximate convex decomposition per link and part
  manifest.json       method, thresholds, per part checks, missing parts, transform finding,
                      sha256 of assembly.json (the sim resyncs when it changes)
  check_home.obj      every hull and every visual mesh placed in the hand frame at home
  check_home.png      Blender render of check_home.obj (palm side), check_home_hand.png close-up

Transform (verified on every part against com_link_mm, see manifest "transform"):
  v_link = inv(F_link) * bed_file_to_hand * (v_stl - [xmin, ymin, 0])
where (xmin, ymin) is the lowest corner of the STL as written (the part is centred on the
bed at (128, 128) after placing its lowest corner at the origin, so subtracting
bed_centre_offset_mm is wrong) and F_link is links[].frame_at_home_hand_m. link_to_hand is
F_link for ordinary parts but the part's own sub-frame for the copied spools and the horn
arms, so it is not used to place geometry.

Convex decomposition: own recursive plane splitting (numpy + scipy ConvexHull), best first on
the piece whose hull sticks out of the part the most, checked on a voxel distance field of
the full resolution part. Only system numpy and scipy are needed; Blender (headless) is used
for the quadric decimation when present, with a vertex clustering fallback.
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from multiprocessing import Pool

import numpy as np
from scipy import ndimage
from scipy.sparse import coo_matrix
from scipy.sparse.csgraph import connected_components
from scipy.spatial import ConvexHull, QhullError, cKDTree

# numpy 2.0 with Accelerate on macOS raises spurious divide/overflow flags in matmul; outputs are
# checked for finite values instead
np.seterr(divide="ignore", over="ignore", invalid="ignore")

TOOL_VERSION = "cad_sync 1.0.0"
LINK_CHECK_VERSION = 2

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", "..", ".."))
CAD = os.path.join(ROOT, "docs", "handkit", "cad")
OUT = os.path.join(ROOT, "docs", "handkit", "sim", "cad_model")
BLENDER = os.environ.get("BLENDER", "/Applications/Blender.app/Contents/MacOS/Blender")

SETTINGS = {
    # triangles of visual/<part>.stl (per part; copies share it, at least min_per_copy each)
    "visual_tris": {"hand": 4000, "palm": 4000, "forearm": 8000},
    "visual_min_tris_per_copy": 800,
    # decimated mesh the plane splitting works on (hull points also take every full
    # resolution vertex of the piece's cell, so this only steers the splits)
    "work_tris": {"hand": 12000, "palm": 20000, "forearm": 16000},
    # max distance from a hull to the part (mm) before the piece is split again
    "max_dist_mm": {"pad": 1.5, "hand": 2.5, "palm": 2.5, "forearm": 4.0},
    # hull budget per part (per copy for copied parts)
    "max_hulls": {"hand": 6, "palm": 12, "forearm": 8},
    # voxel pitch of the distance field (mm)
    "voxel_mm": {"hand": 0.3, "palm": 0.5, "forearm": 1.0},
    # Voronoi lattice shells: the field is built on the morphological closing of the part so
    # the open cells count as solid (the hull is a solid envelope of the lattice)
    "lattice_close_mm": 4.0,
    "max_hull_vertices": 48,
    "split_fractions": [0.06, 0.12, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.88, 0.94],
    "split_top_k": 10,
    "split_modes": ["sumsq", "max"],
}


# ---------------------------------------------------------------- STL io

def read_stl(path):
    """Triangles (T, 3, 3) float64, binary or ascii STL."""
    with open(path, "rb") as f:
        data = f.read()
    if len(data) >= 84:
        n = int.from_bytes(data[80:84], "little")
        if 84 + 50 * n == len(data):
            dt = np.dtype([("n", "<f4", 3), ("v", "<f4", (3, 3)), ("a", "<u2")])
            return np.frombuffer(data, dt, count=n, offset=84)["v"].astype(np.float64)
    text = data.decode("ascii", errors="replace")
    vals = [line.split()[1:4] for line in text.splitlines() if line.strip().startswith("vertex")]
    return np.asarray(vals, dtype=np.float64).reshape(-1, 3, 3)


def write_stl(path, tris, name):
    tris = np.asarray(tris, dtype=np.float64)
    nrm = np.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])
    ln = np.linalg.norm(nrm, axis=1, keepdims=True)
    nrm = np.where(ln > 0, nrm / np.where(ln > 0, ln, 1), 0)
    dt = np.dtype([("n", "<f4", 3), ("v", "<f4", (3, 3)), ("a", "<u2")])
    rec = np.zeros(len(tris), dt)
    rec["n"] = nrm
    rec["v"] = tris
    header = ("HandKit sim " + name).encode()[:80].ljust(80, b" ")
    tmp = path + ".tmp"
    with open(tmp, "wb") as f:
        f.write(header)
        f.write(np.uint32(len(tris)).tobytes())
        f.write(rec.tobytes())
    os.replace(tmp, path)


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def mesh_volume(tris):
    v0, v1, v2 = tris[:, 0], tris[:, 1], tris[:, 2]
    d = np.einsum("ij,ij->i", v0, np.cross(v1, v2)) / 6.0
    vol = d.sum()
    com = (d[:, None] * (v0 + v1 + v2) / 4.0).sum(0) / vol
    return float(vol), com


def m34(rows):
    m = np.eye(4)
    m[:3, :] = np.asarray(rows, dtype=np.float64).reshape(3, 4)
    return m


def apply(m, pts):
    return pts @ m[:3, :3].T + m[:3, 3]


# ---------------------------------------------------------------- sampling and voxels

def _bary(k):
    i, j = np.meshgrid(np.arange(k + 1), np.arange(k + 1), indexing="ij")
    keep = i + j <= k
    a = i[keep] / k
    b = j[keep] / k
    return np.stack([1 - a - b, a, b], 1)


def surface_points(tris, step, max_k=200):
    """Points on the triangles, spacing about step (vertices always included)."""
    e = np.max(np.linalg.norm(tris - np.roll(tris, 1, axis=1), axis=2), axis=1)
    k = np.clip(np.ceil(e / step).astype(int), 1, max_k)
    out = []
    for kk in np.unique(k):
        t = tris[k == kk]
        w = _bary(int(kk))
        for s in range(0, len(t), 200000):
            out.append(np.einsum("pk,tkd->tpd", w, t[s:s + 200000]).reshape(-1, 3))
    return np.concatenate(out) if out else np.zeros((0, 3))


class Field:
    """Voxel solid of one part (or of several, e.g. a whole link) and the distance (mm) from
    any point to it. parts = [(tris, close_mm)]; close_mm > 0 closes that part's lattice."""

    def __init__(self, parts, pitch, fill_union=False):
        self.pitch = pitch
        pad = max(c for _, c in parts) + 4 * pitch
        allp = np.concatenate([t.reshape(-1, 3) for t, _ in parts])
        self.lo = allp.min(0) - pad
        hi = allp.max(0) + pad
        shape = tuple(np.ceil((hi - self.lo) / pitch).astype(int) + 1)
        self.solid_raw = np.zeros(shape, bool)
        self.solid = np.zeros(shape, bool)
        for tris, close_mm in parts:
            occ = np.zeros(shape, bool)
            e = np.max(np.linalg.norm(tris - np.roll(tris, 1, axis=1), axis=2), axis=1)
            small = e <= 0.5 * pitch
            self._mark(occ, tris[small].reshape(-1, 3))
            big = tris[~small]
            for s in range(0, len(big), 50000):
                self._mark(occ, surface_points(big[s:s + 50000], 0.5 * pitch))
            solid = ndimage.binary_fill_holes(occ)
            del occ
            self.solid_raw |= solid
            if close_mm > 0:
                dil = ndimage.distance_transform_edt(~solid) * pitch <= close_mm
                solid = (ndimage.distance_transform_edt(dil) * pitch > close_mm - 0.5 * pitch) | solid
            self.solid |= solid
        if fill_union:
            self.solid = ndimage.binary_fill_holes(self.solid)
        self.dist = (ndimage.distance_transform_edt(~self.solid) * pitch).astype(np.float32)

    def _mark(self, occ, p):
        for s in range(0, len(p), 2000000):
            idx = np.rint((p[s:s + 2000000] - self.lo) / self.pitch).astype(int)
            occ[idx[:, 0], idx[:, 1], idx[:, 2]] = True

    def outside(self, pts):
        c = ((pts - self.lo) / self.pitch).T
        d = ndimage.map_coordinates(self.dist, c, order=1, mode="constant", cval=1e3)
        return np.maximum(d - 0.5 * self.pitch, 0.0)

    def solid_centres(self, raw=True):
        idx = np.argwhere(self.solid_raw if raw else self.solid)
        return idx * self.pitch + self.lo


# ---------------------------------------------------------------- convex pieces

def hull_of(pts):
    pts = np.unique(np.round(pts, 6), axis=0)
    if len(pts) < 4:
        return None
    try:
        return ConvexHull(pts)
    except QhullError:
        try:
            return ConvexHull(pts, qhull_options="QJ")
        except QhullError:
            return None


def hull_excess(hull, field):
    """Largest distance (mm) from the hull boundary to the part."""
    if hull is None:
        return 0.0
    tri = hull.points[hull.simplices]
    p = surface_points(tri, field.pitch, max_k=400)
    return float(field.outside(p).max()) if len(p) else 0.0


def clip(tris, n, d, side):
    """Part of the triangle soup where side * (x . n - d) >= 0 (Sutherland Hodgman)."""
    s = (tris @ n - d) * side
    inside = s >= 0
    cnt = inside.sum(1)
    out = [tris[cnt == 3]]
    ar = np.arange(3)
    m1 = cnt == 1
    if m1.any():
        t, ss, ins = tris[m1], s[m1], inside[m1]
        i = np.argmax(ins, 1)
        idx = (i[:, None] + ar) % 3
        t = np.take_along_axis(t, idx[:, :, None], 1)
        ss = np.take_along_axis(ss, idx, 1)
        a, b, c = t[:, 0], t[:, 1], t[:, 2]
        pb = a + (b - a) * (ss[:, 0] / (ss[:, 0] - ss[:, 1]))[:, None]
        pc = a + (c - a) * (ss[:, 0] / (ss[:, 0] - ss[:, 2]))[:, None]
        out.append(np.stack([a, pb, pc], 1))
    m2 = cnt == 2
    if m2.any():
        t, ss, ins = tris[m2], s[m2], inside[m2]
        j = np.argmin(ins, 1)
        idx = (j[:, None] + ar + 1) % 3
        t = np.take_along_axis(t, idx[:, :, None], 1)
        ss = np.take_along_axis(ss, idx, 1)
        a, b, c = t[:, 0], t[:, 1], t[:, 2]
        pa = a + (c - a) * (ss[:, 0] / (ss[:, 0] - ss[:, 2]))[:, None]
        pb = b + (c - b) * (ss[:, 1] / (ss[:, 1] - ss[:, 2]))[:, None]
        out.append(np.stack([a, b, pb], 1))
        out.append(np.stack([a, pb, pa], 1))
    return np.concatenate(out)


class Piece:
    def __init__(self, tris, planes, field):
        self.tris = tris
        self.planes = planes  # list of (n, d, side)
        self.hull = hull_of(tris.reshape(-1, 3))
        self.volume = self.hull.volume if self.hull is not None else 0.0
        self.excess = hull_excess(self.hull, field)
        self.splittable = self.hull is not None and len(tris) >= 8


def split_candidates(piece, fractions, diagonals=False):
    v = np.unique(piece.tris.reshape(-1, 3), axis=0)
    c = v.mean(0)
    w, vec = np.linalg.eigh(np.cov((v - c).T))
    axes = []
    pa = list(vec.T[::-1])
    diag = [(pa[i] + sg * pa[j]) / np.sqrt(2) for i, j in ((0, 1), (0, 2), (1, 2)) for sg in (1, -1)] \
        if diagonals else []
    for a in pa + list(np.eye(3)) + diag:
        a = a / np.linalg.norm(a)
        if all(abs(a @ b) < 0.97 for b in axes):
            axes.append(a)
    for a in axes:
        pr = v @ a
        lo, hi = pr.min(), pr.max()
        if hi - lo < 1e-6:
            continue
        for f in fractions:
            yield a, lo + f * (hi - lo)


def components(tris, min_frac=0.02):
    """Connected pieces of a triangle soup (vertices welded at 1e-5 mm); slivers below
    min_frac of the triangles join the nearest larger piece."""
    if len(tris) == 0:
        return []
    key = np.round(tris.reshape(-1, 3) * 1e5).astype(np.int64)
    _, inv = np.unique(key, axis=0, return_inverse=True)
    inv = inv.reshape(-1, 3)
    nv = int(inv.max()) + 1
    rows = np.concatenate([inv[:, 0], inv[:, 1]])
    cols = np.concatenate([inv[:, 1], inv[:, 2]])
    g = coo_matrix((np.ones(len(rows), bool), (rows, cols)), shape=(nv, nv))
    _, lab = connected_components(g, directed=False)
    tl = lab[inv[:, 0]]
    groups = [tris[tl == u] for u in np.unique(tl)]
    if len(groups) == 1:
        return groups
    groups.sort(key=len, reverse=True)
    big = [g for g in groups if len(g) >= max(4, min_frac * len(tris))] or groups[:1]
    small = [g for g in groups if not any(g is b for b in big)]
    big = [list([b]) for b in big]
    cents = np.array([np.concatenate(b).reshape(-1, 3).mean(0) for b in big])
    for g in small:
        i = int(np.argmin(np.linalg.norm(cents - g.reshape(-1, 3).mean(0), axis=1)))
        big[i].append(g)
    return [np.concatenate(b) for b in big]


def best_split(piece, field, settings, room, mode):
    """Split piece by the best plane; each side may fall apart in several connected pieces
    (room = how many pieces may replace this one). The split_top_k planes with the smallest
    summed child hull volume are scored by the child distances: mode "max" takes the worst
    child, mode "sumsq" the sum of squares."""
    cands = []
    for n, d in split_candidates(piece, settings["split_fractions"], diagonals=True):
        a = clip(piece.tris, n, d, 1.0)
        b = clip(piece.tris, n, d, -1.0)
        if len(a) < 4 or len(b) < 4:
            continue
        sides = [(1.0, components(a)), (-1.0, components(b))]
        if sum(len(c) for _, c in sides) > room:
            sides = [(1.0, [a]), (-1.0, [b])]
        hulls = [hull_of(c.reshape(-1, 3)) for _, cs in sides for c in cs]
        if any(h is None for h in hulls):
            continue
        cands.append((sum(h.volume for h in hulls), n, d, sides))
    if not cands:
        return None
    cands.sort(key=lambda c: c[0])
    best = None
    for vol, n, d, sides in cands[: settings["split_top_k"]]:
        kids = [Piece(c, piece.planes + [(n, d, side)], field) for side, cs in sides for c in cs]
        ex = [k.excess for k in kids]
        if mode == "max":
            key = (round(max(ex) / field.pitch), len(kids), vol)
        else:
            key = (sum(e * e for e in ex), vol)
        if best is None or key < best[0]:
            best = (key, kids)
    return best[1]


def decompose_greedy(work, field, threshold, budget, settings, mode):
    pieces = [Piece(c, [], field) for c in components(work)][:budget]
    while len(pieces) < budget:
        cand = [p for p in pieces if p.splittable and p.excess > threshold]
        if not cand:
            break
        p = max(cand, key=lambda q: q.excess)
        res = best_split(p, field, settings, budget - len(pieces) + 1, mode)
        if res is None:
            p.splittable = False
            continue
        pieces.remove(p)
        pieces.extend(q for q in res if q.hull is not None)
    return pieces


def decompose(work, field, threshold, budget, settings):
    """Best first splitting, once per scoring mode; keeps the result with the smallest worst
    distance (then the smallest hull volume)."""
    best = None
    for mode in settings["split_modes"]:
        pieces = decompose_greedy(work, field, threshold, budget, settings, mode)
        worst = max(p.excess for p in pieces)
        key = (round(worst / field.pitch), sum(p.volume for p in pieces))
        if best is None or key < best[0]:
            best = (key, pieces, mode)
        if worst <= threshold:
            break
    return best[1], best[2]


def reduce_hull(pts, k):
    """At most k hull vertices: start from the extremes along the principal axes, then add the
    vertex farthest outside the current hull until k (smallest Hausdorff loss, unlike farthest
    point sampling)."""
    h = hull_of(pts)
    if h is None:
        return None
    hv = h.points[h.vertices]
    if len(hv) <= k:
        return hv
    c = hv.mean(0)
    _, vec = np.linalg.eigh(np.cov((hv - c).T))
    sel = set()
    for a in vec.T:
        pr = hv @ a
        sel.update((int(np.argmax(pr)), int(np.argmin(pr))))
    sel.add(int(np.argmax(np.linalg.norm(hv - c, axis=1))))
    while True:
        idx = sorted(sel)
        hs = hull_of(hv[idx])
        if hs is None:
            d = np.linalg.norm(hv - hv[idx].mean(0), axis=1)
            d[idx] = -1
            sel.add(int(np.argmax(d)))
            continue
        sel = {idx[i] for i in hs.vertices}
        if len(sel) >= k:
            break
        out = (hv @ hs.equations[:, :3].T + hs.equations[:, 3]).max(1)
        i = int(np.argmax(out))
        if out[i] < 1e-4:
            break
        sel.add(i)
    return hv[sorted(sel)]


def final_hulls(pieces, full_verts, max_v):
    """Hull vertices of each piece: its work points plus the full resolution vertices of its
    cell (a vertex shared by several pieces of one cell goes to the nearest one)."""
    owner = np.full(len(full_verts), -1)
    best = np.full(len(full_verts), np.inf)
    for i, p in enumerate(pieces):
        mask = np.ones(len(full_verts), bool)
        for n, d, side in p.planes:
            mask &= (full_verts @ n - d) * side >= -1e-9
        idx = np.nonzero(mask)[0]
        if len(idx) == 0:
            continue
        dist, _ = cKDTree(p.tris.reshape(-1, 3)).query(full_verts[idx])
        upd = dist < best[idx]
        best[idx[upd]] = dist[upd]
        owner[idx[upd]] = i
    out = []
    for i, p in enumerate(pieces):
        hv = reduce_hull(np.concatenate([p.tris.reshape(-1, 3), full_verts[owner == i]]), max_v)
        if hv is not None:
            out.append(hv)
    return out


# ---------------------------------------------------------------- decimation fallback

def cluster_decimate(tris, target):
    """Vertex clustering to about target triangles (fallback when Blender is missing)."""
    pts = tris.reshape(-1, 3)
    ext = np.ptp(pts, 0).max()
    lo_h, hi_h = ext / 2000.0, ext / 4.0
    best = None
    for _ in range(18):
        h = np.sqrt(lo_h * hi_h)
        key = np.floor((pts - pts.min(0)) / h).astype(np.int64)
        _, inv = np.unique(key, axis=0, return_inverse=True)
        inv = inv.reshape(-1, 3)
        ok = (inv[:, 0] != inv[:, 1]) & (inv[:, 1] != inv[:, 2]) & (inv[:, 0] != inv[:, 2])
        f = np.unique(np.sort(inv[ok], 1), axis=0, return_index=True)[1]
        nt = len(f)
        best = (h, inv, ok, f)
        if abs(nt - target) < 0.1 * target:
            break
        if nt > target:
            lo_h = h
        else:
            hi_h = h
    h, inv, ok, f = best
    nv = inv.max() + 1
    cnt = np.bincount(inv.ravel(), minlength=nv)
    rep = np.stack([np.bincount(inv.ravel(), weights=pts[:, k], minlength=nv) for k in range(3)], 1)
    rep /= np.maximum(cnt, 1)[:, None]
    return rep[inv[ok][f]]


BLENDER_DECIMATE = r'''
import bpy, json, sys
jobs = json.load(open(sys.argv[sys.argv.index("--") + 1]))
bpy.ops.wm.read_factory_settings(use_empty=True)
for job in jobs:
    bpy.ops.wm.stl_import(filepath=job["src"], forward_axis="Y", up_axis="Z", global_scale=1.0)
    obj = bpy.context.selected_objects[0]
    n = len(obj.data.polygons)
    for out, target in ((job["visual_out"], job["visual_target"]), (job["work_out"], job["work_target"])):
        for m in list(obj.modifiers):
            obj.modifiers.remove(m)
        if target < n:
            m = obj.modifiers.new("dec", "DECIMATE")
            m.decimate_type = "COLLAPSE"
            m.ratio = target / n
            m.use_collapse_triangulate = True
        bpy.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        bpy.ops.wm.stl_export(filepath=out, export_selected_objects=True, apply_modifiers=True,
                              ascii_format=False, forward_axis="Y", up_axis="Z", global_scale=1.0)
    mesh = obj.data
    bpy.data.objects.remove(obj)
    bpy.data.meshes.remove(mesh)
    print("CADSYNC_DONE", job["name"], n, flush=True)
'''


def run_blender_decimate(jobs, tmp, nproc=2):
    """Decimate with Blender (collapse); returns the set of part names it finished."""
    if not jobs or not os.path.exists(BLENDER):
        return set()
    script = os.path.join(tmp, "decimate.py")
    with open(script, "w") as f:
        f.write(BLENDER_DECIMATE)
    jobs = sorted(jobs, key=lambda j: -os.path.getsize(j["src"]))
    chunks = [jobs[i::nproc] for i in range(nproc)]
    procs = []
    for i, ch in enumerate(chunks):
        if not ch:
            continue
        jp = os.path.join(tmp, "jobs_%d.json" % i)
        with open(jp, "w") as f:
            json.dump(ch, f)
        procs.append(subprocess.Popen(
            [BLENDER, "-b", "--factory-startup", "-P", script, "--", jp],
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True))
    done = set()
    for p in procs:
        out, _ = p.communicate()
        for line in out.splitlines():
            if line.startswith("CADSYNC_DONE"):
                done.add(line.split()[1])
    return done


# ---------------------------------------------------------------- per part

def part_class(part):
    if part["link"] == "forearm":
        return "forearm"
    if part["link"] == "palm":
        return "palm"
    return "hand"


def process_part(job):
    t0 = time.time()
    name, cls, settings = job["name"], job["cls"], job["settings"]
    tris = read_stl(job["src"])
    raw_min = tris.reshape(-1, 3).min(0)
    off = np.array([raw_min[0], raw_min[1], 0.0])
    vol, com = mesh_volume(tris)

    # transform checks
    occ = job["occurrences"]
    flink = np.array(job["link_frame_home"])
    place = [np.linalg.inv(flink) @ m34(o["bed_file_to_hand"]) @ _translate(-off) for o in occ]
    ref = np.linalg.inv(m34(occ[0]["link_to_hand"])) @ m34(occ[0]["bed_file_to_hand"]) @ _translate(-off)
    com_err = float(np.linalg.norm(apply(ref, com) - np.array(job["com_link_mm"])))
    ref_bed = np.linalg.inv(m34(occ[0]["link_to_hand"])) @ m34(occ[0]["bed_file_to_hand"]) @ _translate(
        -np.array(job["bed_centre_offset_mm"]))
    com_err_bed = float(np.linalg.norm(apply(ref_bed, com) - np.array(job["com_link_mm"])))
    corners = np.array([[x, y, z] for x in (0, 1) for y in (0, 1) for z in (0, 1)], float)
    corners = raw_min + corners * np.ptp(tris.reshape(-1, 3), 0)
    pose_err = 0.0
    for o, m in zip(occ, place):
        pg = job["power_grasp"].get(o["name"])
        if pg is None:
            continue
        mpg = np.linalg.inv(np.array(pg["link_frame"])) @ m34(pg["bed_file_to_hand"]) @ _translate(-off)
        pose_err = max(pose_err, float(np.abs(apply(mpg, corners) - apply(m, corners)).max()))

    # distance field and decomposition
    pitch = settings["voxel_mm"][cls]
    close = settings["lattice_close_mm"] if job["lattice"] else 0.0
    field = Field([(tris, close)], pitch)
    thr = settings["max_dist_mm"]["pad" if job["look"] == "Pad" and cls != "forearm" else cls]
    budget = settings["max_hulls"][cls]
    # the greedy search depends on the work mesh: when the Blender one misses the threshold,
    # a vertex clustered work mesh is tried too and the better decomposition kept
    works = []
    if job.get("work") and os.path.exists(job["work"]):
        works.append(("blender_collapse", lambda: read_stl(job["work"])))
    works.append(("vertex_clustering", lambda: cluster_decimate(tris, settings["work_tris"][cls])))
    best = None
    for wname, load in works:
        w = load()
        ps, md = decompose(w, field, thr, budget, settings)
        worst = max(p.excess for p in ps)
        key = (round(worst / pitch), sum(p.volume for p in ps))
        if best is None or key < best[0]:
            best = (key, ps, md, w, wname)
        if worst <= thr:
            break
    _, pieces, mode, work, work_method = best
    full_verts = np.unique(tris.reshape(-1, 3), axis=0)
    hulls = final_hulls(pieces, full_verts, settings["max_hull_vertices"])
    final = [hull_of(h) for h in hulls]
    excess = [hull_excess(h, field) for h in final]
    hull_vol = float(sum(h.volume for h in final if h is not None))

    # coverage: how far the part sticks out of the union of hulls
    rng = np.random.default_rng(0)
    sv = full_verts if len(full_verts) <= 150000 else full_verts[rng.choice(len(full_verts), 150000, replace=False)]
    outd = np.full(len(sv), np.inf)
    for h in final:
        if h is None:
            continue
        outd = np.minimum(outd, (sv @ h.equations[:, :3].T + h.equations[:, 3]).max(1))
    outd = np.maximum(outd, 0)

    # visual mesh, every copy, link frame, metres
    vis_src = job.get("visual")
    vis = read_stl(vis_src) if vis_src and os.path.exists(vis_src) else None
    per_copy = max(settings["visual_min_tris_per_copy"], settings["visual_tris"][cls] // len(occ))
    vis_method = "blender_collapse"
    if vis is None:
        vis = cluster_decimate(tris, per_copy)
        vis_method = "vertex_clustering"
    vis_bbox_err = float(np.abs(np.concatenate([vis.reshape(-1, 3).min(0) - raw_min,
                                                vis.reshape(-1, 3).max(0) - tris.reshape(-1, 3).max(0)])).max())
    vis_all = np.concatenate([apply(m, vis.reshape(-1, 3)).reshape(-1, 3, 3) for m in place]) * 1e-3
    write_stl(os.path.join(job["out"], "visual", name + ".stl"), vis_all, name)

    for h in hulls:
        if not np.isfinite(h).all():
            raise ValueError("non finite hull vertex in " + name)
    entries = []
    for o, m in zip(occ, place):
        e = {"part": name, "material": job["material"],
             "hulls": [np.round(apply(m, h) * 1e-3, 7).tolist() for h in hulls]}
        if len(occ) > 1:
            e["occurrence"] = o["name"]
        entries.append(e)

    allv = np.concatenate([apply(m, full_verts) for m in place]) * 1e-3
    manifest = {
        "source_stl": os.path.relpath(job["src"], ROOT),
        "source_sha256": job["sha"],
        "cache_key": job["key"],
        "link": job["link"],
        "material": job["material"],
        "look": job["look"],
        "class": cls,
        "copies": len(occ),
        "lattice_envelope": bool(job["lattice"]),
        "threshold_mm": thr,
        "hull_budget": budget,
        "voxel_mm": pitch,
        "triangles_in": int(len(tris)),
        "triangles_work": int(len(work)),
        "triangles_out": int(len(vis_all)),
        "triangles_out_per_copy": int(len(vis)),
        "visual_method": vis_method,
        "visual_bbox_error_mm": round(vis_bbox_err, 3),
        "hull_count": len(hulls),
        "split_mode": mode,
        "work_mesh": work_method,
        "hull_vertices_max": int(max(len(h) for h in hulls)) if hulls else 0,
        "max_hull_to_surface_mm": round(max(excess) if excess else 0.0, 3),
        "hull_to_surface_mm": [round(x, 3) for x in excess],
        "over_threshold": bool(excess and max(excess) > thr + 1e-9),
        "mesh_volume_mm3": round(vol, 1),
        "hull_volume_mm3": round(hull_vol, 1),
        "hull_over_mesh_volume": round(hull_vol / vol, 3) if vol > 0 else None,
        "surface_outside_hulls_max_mm": round(float(outd.max()), 3),
        "surface_outside_hulls_p99_mm": round(float(np.percentile(outd, 99)), 3),
        "bbox_link_m": [np.round(allv.min(0), 6).tolist(), np.round(allv.max(0), 6).tolist()],
        "com_check_error_mm": round(com_err, 6),
        "com_check_error_if_bed_offset_subtracted_mm": round(com_err_bed, 3),
        "home_vs_power_grasp_mm": round(pose_err, 4),
        "seconds": round(time.time() - t0, 1),
    }
    return name, entries, manifest


def _translate(v):
    m = np.eye(4)
    m[:3, 3] = v
    return m


def link_check(job):
    """Distance from each part's hulls to the union of every part of its link (visual meshes,
    lattices closed, enclosed cavities filled): a hull filling a pad's concave side over the core
    is harmless."""
    t0 = time.time()
    parts = []
    for name, close in job["parts"]:
        p = os.path.join(job["out"], "visual", name + ".stl")
        if os.path.exists(p):
            parts.append((read_stl(p) * 1e3, close))
    if not parts:
        return job["link"], {}
    field = Field(parts, job["pitch"], fill_union=True)
    res = {}
    for e in job["entries"]:
        worst = 0.0
        for h in e["hulls"]:
            worst = max(worst, hull_excess(hull_of(np.array(h) * 1e3), field))
        res[e["part"]] = max(res.get(e["part"], 0.0), round(worst, 3))
    return job["link"], {"max_hull_outside_link_mm": res, "voxel_mm": job["pitch"], "version": LINK_CHECK_VERSION,
                         "seconds": round(time.time() - t0, 1)}


# ---------------------------------------------------------------- check scene

RENDER = r'''
import bpy, sys, math
from mathutils import Vector
argv = sys.argv[sys.argv.index("--") + 1:]
obj_path, png_full, png_hand = argv
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.wm.obj_import(filepath=obj_path, forward_axis="Y", up_axis="Z")
sc = bpy.context.scene
def mat(name, rgba):
    m = bpy.data.materials.new(name)
    m.diffuse_color = rgba
    for attr, val in (("surface_render_method", "BLENDED"), ("blend_method", "BLEND")):
        if hasattr(m, attr):
            try:
                setattr(m, attr, val)
            except Exception:
                pass
    return m
grey = mat("visual", (0.62, 0.64, 0.68, 1.0))
fill = mat("hull_fill", (1.0, 0.45, 0.1, 0.30))
wire = mat("hull_wire", (0.85, 0.25, 0.0, 1.0))
objs = list(sc.objects)
for o in objs:
    o.data.materials.clear()
    if o.name.startswith("collision"):
        o.data.materials.append(fill)
        w = o.copy(); w.data = o.data.copy(); sc.collection.objects.link(w)
        w.data.materials.clear(); w.data.materials.append(wire)
        mod = w.modifiers.new("wire", "WIREFRAME"); mod.thickness = 0.00025
        mod.use_even_offset = False; mod.use_boundary = False; mod.offset = 0.0
    else:
        o.data.materials.append(grey)
sc.render.engine = "BLENDER_WORKBENCH"
sc.display.shading.light = "STUDIO"
sc.display.shading.color_type = "MATERIAL"
sc.display.shading.show_cavity = False
sc.world = bpy.data.worlds.new("w"); sc.world.color = (1, 1, 1)
sc.render.resolution_x, sc.render.resolution_y = 1400, 1800
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
sc.collection.objects.link(cam); sc.camera = cam
cam.data.type = "ORTHO"
cam.rotation_euler = (math.radians(90), 0, 0)
import numpy as np
allv = []
for o in objs:
    a = np.empty(len(o.data.vertices) * 3)
    o.data.vertices.foreach_get("co", a)
    allv.append(a.reshape(-1, 3))
allv = np.concatenate(allv)
def frame(zmin):
    pts = allv[allv[:, 2] >= zmin]
    pts = pts if len(pts) else allv
    lo, hi = Vector(pts.min(0)), Vector(pts.max(0))
    c = (lo + hi) / 2
    cam.location = (c.x, lo.y - 1.0, c.z)
    cam.data.ortho_scale = 1.08 * max((hi.x - lo.x) * 1800 / 1400, hi.z - lo.z)
    cam.data.clip_end = 5.0
frame(-10.0); sc.render.filepath = png_full; bpy.ops.render.render(write_still=True)
frame(-0.02); sc.render.filepath = png_hand; bpy.ops.render.render(write_still=True)
'''


def write_check_obj(path, collision, links_frames, visual_dir, part_links):
    lines = ["# HandKit cad_sync check scene, hand frame at home, metres", "o collision_hulls"]
    vi = 1
    vis_lines = ["o visual_meshes"]
    for link, entries in collision["links"].items():
        f = links_frames[link]
        for e in entries:
            for h in e["hulls"]:
                pts = apply(f, np.array(h))
                hull = hull_of(pts)
                if hull is None:
                    continue
                lines += ["v %.6f %.6f %.6f" % tuple(p) for p in hull.points]
                lines += ["f %d %d %d" % tuple(vi + s) for s in hull.simplices]
                vi += len(hull.points)
    for part, link in sorted(part_links.items()):
        p = os.path.join(visual_dir, part + ".stl")
        if not os.path.exists(p):
            continue
        t = apply(links_frames[link], read_stl(p).reshape(-1, 3))
        vis_lines += ["v %.6f %.6f %.6f" % tuple(q) for q in t]
        n = len(t) // 3
        idx = vi + np.arange(n * 3).reshape(n, 3)
        vis_lines += ["f %d %d %d" % tuple(r) for r in idx]
        vi += len(t)
    with open(path + ".tmp", "w") as fh:
        fh.write("\n".join(lines + vis_lines) + "\n")
    os.replace(path + ".tmp", path)


# ---------------------------------------------------------------- main

def write_if_changed(path, text):
    if os.path.exists(path):
        with open(path) as f:
            if f.read() == text:
                return False
    with open(path + ".tmp", "w") as f:
        f.write(text)
    os.replace(path + ".tmp", path)
    return True


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--force", action="store_true", help="redo every part")
    ap.add_argument("--parts", default="", help="comma separated part names (default: all)")
    ap.add_argument("--workers", type=int, default=4, help="processes, at most 4")
    ap.add_argument("--no-render", action="store_true", help="skip the Blender check render")
    args = ap.parse_args()
    t_start = time.time()

    asm_path = os.path.join(CAD, "assembly.json")
    asm_sha = sha256_file(asm_path)
    asm = json.load(open(asm_path))
    os.makedirs(os.path.join(OUT, "visual"), exist_ok=True)

    links = {l["name"]: l for l in asm["links"]}
    parts = {p["name"]: p for p in asm["parts"]}
    frames_home = {}
    for name, l in links.items():
        f = np.eye(4)
        f[:3, :3] = np.array(l["frame_at_home_hand_m"]["rotation"])
        f[:3, 3] = np.array(l["frame_at_home_hand_m"]["origin"]) * 1000.0
        frames_home[name] = f
    occ = {"home": {}, "power_grasp": {}}
    for o in asm["occurrences"]:
        occ.setdefault(o["pose"], {}).setdefault(o["part"], []).append(o)
    # link frame at power_grasp: link_to_hand of an occurrence whose home link_to_hand is the link frame
    frames_pg = {}
    for o in asm["occurrences"]:
        if o["pose"] != "home" or o["link"] in frames_pg:
            continue
        if np.abs(m34(o["link_to_hand"]) - frames_home[o["link"]]).max() < 1e-6:
            pg = [q for q in occ["power_grasp"].get(o["part"], []) if q["name"] == o["name"]]
            if pg:
                frames_pg[o["link"]] = m34(pg[0]["link_to_hand"])
    sub_frame_parts = sorted({o["part"] for o in asm["occurrences"] if o["pose"] == "home"
                              and np.abs(m34(o["link_to_hand"]) - frames_home[o["link"]]).max() > 1e-6})

    surfaces = []
    lat_path = os.path.join(CAD, "voronoi", "lattices.json")
    if os.path.exists(lat_path):
        surfaces = [s["surface"] for s in json.load(open(lat_path)).get("surfaces", [])]
    lattice = {s + "_shell" for s in surfaces}
    if "palm" in surfaces:
        lattice.add("palm_cover")
    if any(s.startswith("forearm_cover") for s in surfaces):
        lattice |= {p for p in parts if p.startswith("forearm_cover")}

    settings_key = hashlib.sha256(json.dumps([TOOL_VERSION, SETTINGS], sort_keys=True).encode()).hexdigest()
    prev_manifest, prev_collision = {}, {}
    try:
        prev_manifest = json.load(open(os.path.join(OUT, "manifest.json")))
        prev_collision = json.load(open(os.path.join(OUT, "collision.json")))
    except (OSError, ValueError):
        pass
    prev_parts = prev_manifest.get("parts", {})
    prev_entries = {}
    for link, entries in prev_collision.get("links", {}).items():
        for e in entries:
            prev_entries.setdefault(e["part"], []).append(e)

    only = {s for s in args.parts.split(",") if s}
    missing, jobs, results = [], [], {}
    for link in links.values():
        for pname in link["parts"]:
            p = parts.get(pname)
            stl = p and p.get("files", {}).get("stl")
            src = stl and os.path.join(CAD, stl)
            if not src or not os.path.exists(src) or pname not in occ["home"]:
                missing.append({"part": pname, "link": link["name"],
                                "reason": "no STL" if not (src and os.path.exists(src)) else "no home occurrence"})
                continue
            sha = sha256_file(src)
            pocc = occ["home"][pname]
            pg = {}
            for q in occ["power_grasp"].get(pname, []):
                if p["link"] in frames_pg:
                    pg[q["name"]] = {"bed_file_to_hand": q["bed_file_to_hand"],
                                     "link_frame": frames_pg[p["link"]].tolist()}
            meta = [sha, settings_key, p["link"], p["material"], p.get("look"), pname in lattice,
                    [o["bed_file_to_hand"] for o in pocc], frames_home[p["link"]].tolist()]
            key = hashlib.sha256(json.dumps(meta, sort_keys=True).encode()).hexdigest()
            cls = part_class(p)
            if (not args.force and (not only or pname not in only) and prev_parts.get(pname, {}).get("cache_key") == key
                    and pname in prev_entries and os.path.exists(os.path.join(OUT, "visual", pname + ".stl"))):
                results[pname] = (prev_entries[pname], prev_parts[pname], True)
                continue
            if only and pname not in only:
                if pname in prev_entries and pname in prev_parts:
                    results[pname] = (prev_entries[pname], prev_parts[pname], True)
                continue
            jobs.append({"name": pname, "src": src, "sha": sha, "key": key, "cls": cls, "link": p["link"],
                         "material": p["material"], "look": p.get("look"), "lattice": pname in lattice,
                         "occurrences": pocc, "power_grasp": pg, "com_link_mm": p["com_link_mm"],
                         "link_frame_home": frames_home[p["link"]].tolist(),
                         "bed_centre_offset_mm": asm.get("bed_centre_offset_mm", [128.0, 128.0, 0.0]),
                         "settings": SETTINGS, "out": OUT})

    tmp = tempfile.mkdtemp(prefix="cad_sync_")
    try:
        if jobs:
            bjobs = []
            for j in jobs:
                cls = j["cls"]
                per_copy = max(SETTINGS["visual_min_tris_per_copy"], SETTINGS["visual_tris"][cls] // len(j["occurrences"]))
                j["visual"] = os.path.join(tmp, j["name"] + "_visual.stl")
                j["work"] = os.path.join(tmp, j["name"] + "_work.stl")
                bjobs.append({"name": j["name"], "src": j["src"], "visual_out": j["visual"], "visual_target": per_copy,
                              "work_out": j["work"], "work_target": SETTINGS["work_tris"][cls]})
            t = time.time()
            done = run_blender_decimate(bjobs, tmp)
            print("decimated %d/%d parts with Blender in %.0f s" % (len(done), len(jobs), time.time() - t), flush=True)
            jobs.sort(key=lambda j: -os.path.getsize(j["src"]))
            with Pool(max(1, min(4, args.workers, len(jobs)))) as pool:
                for name, entries, man in pool.imap_unordered(process_part, jobs):
                    results[name] = (entries, man, False)
                    print("%-28s %-8s tris %8d -> %5d  hulls %2d  max %.2f mm (thr %.1f)%s  %5.1f s" % (
                        name, man["material"], man["triangles_in"], man["triangles_out"], man["hull_count"],
                        man["max_hull_to_surface_mm"], man["threshold_mm"],
                        "  OVER" if man["over_threshold"] else "", man["seconds"]), flush=True)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    for name, (entries, man, cached) in sorted(results.items()):
        if cached:
            print("%-28s cached  hulls %2d  max %.2f mm" % (name, man["hull_count"], man["max_hull_to_surface_mm"]))

    # assemble outputs in link order
    collision = {"method": "approximate convex decomposition by recursive plane splitting (cad_sync); "
                           "each hull is the convex hull of the part's vertices in one cell, at most %d vertices"
                           % SETTINGS["max_hull_vertices"],
                 "units": "m, link frame", "links": {}}
    man_parts = {}
    part_links = {}
    for link in links.values():
        lst = []
        for pname in link["parts"]:
            if pname in results:
                lst.extend(results[pname][0])
                man_parts[pname] = results[pname][1]
                part_links[pname] = link["name"]
        collision["links"][link["name"]] = lst

    worst = max((m["max_hull_to_surface_mm"] for m in man_parts.values()), default=0.0)

    # link level check: hulls against the union of every part of their link
    redone = {n for n, r in results.items() if not r[2]}
    prev_checks = prev_manifest.get("link_checks", {})
    link_checks, ljobs = {}, []
    for lname, entries in collision["links"].items():
        names = [n for n in links[lname]["parts"] if n in man_parts]
        if not names:
            continue
        if lname in prev_checks and not redone & set(names) and \
                prev_checks[lname].get("version") == LINK_CHECK_VERSION and \
                set(prev_checks[lname].get("max_hull_outside_link_mm", {})) == set(names):
            link_checks[lname] = prev_checks[lname]
            continue
        cls = man_parts[names[0]]["class"]
        ljobs.append({"link": lname, "out": OUT, "pitch": SETTINGS["voxel_mm"][cls], "entries": entries,
                      "parts": [(n, SETTINGS["lattice_close_mm"] if n in lattice else 0.0) for n in names]})
    if ljobs:
        t = time.time()
        with Pool(max(1, min(4, args.workers, len(ljobs)))) as pool:
            for lname, res in pool.imap_unordered(link_check, ljobs):
                link_checks[lname] = res
        print("link level checks of %d links in %.0f s" % (len(ljobs), time.time() - t), flush=True)
    worst_link = max((v for c in link_checks.values() for v in c.get("max_hull_outside_link_mm", {}).values()),
                     default=0.0)
    manifest = {
        "tool": TOOL_VERSION,
        "assembly_json": os.path.relpath(asm_path, ROOT),
        "assembly_sha256": asm_sha,
        "settings_sha256": settings_key,
        "units": "outputs in m, link frame; diagnostics in mm",
        "method": {
            "visual": "Blender collapse decimation (headless) of each parts/<part>.stl, vertex clustering fallback; "
                      "copies of a part merged into one file in the link frame",
            "collision": "best first recursive plane splitting of a decimated work mesh: the piece whose hull sticks "
                         "out of the part the most is split next, until every piece is under the threshold or the "
                         "budget is used. Candidate planes: 3 principal axes, 3 world axes and 6 principal "
                         "diagonals of the piece, cut at split_fractions of its extent; triangles are clipped at the "
                         "plane so each side is closed by the edge intersection points, and each side falls apart "
                         "into its connected pieces (budget permitting). Among the split_top_k planes with the "
                         "smallest summed child hull volume, the one with the best child distances wins (mode "
                         "sumsq: sum of squares, mode max: worst child); both modes are run and the better "
                         "decomposition kept. Final hull = convex hull of the piece's work points plus the full "
                         "resolution vertices of its cell, reduced to max_hull_vertices by greedy insertion (start "
                         "at the principal extremes, add the vertex farthest outside until the cap)",
            "distance": "max over hull boundary samples of the distance to the part, from a voxel distance field of "
                        "the full resolution part (filled solid, accuracy about half a voxel); enclosed bores and "
                        "cavities filled by a hull are not counted, only hull surface outside the part",
            "link_check": "link_checks[link].max_hull_outside_link_mm: the same distance measured against the "
                          "union of every part of the link (visual meshes, lattices closed, cavities the parts enclose "
                          "together filled); a pad hull that fills the pad's concave side over the core, or a cover "
                          "hull that spans the forearm's inside, counts zero there",
            "lattice": "Voronoi lattice shells and covers are measured against the morphological closing of the part "
                       "(radius lattice_close_mm), so their hulls are a solid envelope of the lattice",
            "settings": SETTINGS,
        },
        "transform": {
            "formula": "v_link_m = 1e-3 * inv(F_link) * bed_file_to_hand(home) * (v_stl - [xmin, ymin, 0])",
            "finding": "parts/<part>.stl is centred on the bed at (128, 128) after its lowest corner was put at the "
                       "origin; bed_file_to_hand expects the lowest corner frame, so the STL's own min corner "
                       "(x, y; z is already 0) must be subtracted. Subtracting bed_centre_offset_mm (128, 128, 0) or "
                       "nothing leaves the parts off their links by the half print size. F_link is "
                       "links[].frame_at_home_hand_m; occurrences[].link_to_hand equals it except for %s, where it is "
                       "the part's own sub-frame (com_link_mm is given in that sub-frame)" % ", ".join(sub_frame_parts),
            "com_check_max_error_mm": max((m["com_check_error_mm"] for m in man_parts.values()), default=None),
            "com_check_min_error_if_bed_offset_subtracted_mm": min(
                (m["com_check_error_if_bed_offset_subtracted_mm"] for m in man_parts.values()), default=None),
            "home_vs_power_grasp_max_mm": max((m["home_vs_power_grasp_mm"] for m in man_parts.values()), default=None),
            "parts_with_sub_frame": sub_frame_parts,
        },
        "missing": missing,
        "totals": {
            "parts": len(man_parts),
            "hulls": sum(len(e["hulls"]) for l in collision["links"].values() for e in l),
            "hulls_per_link": {k: sum(len(e["hulls"]) for e in v) for k, v in collision["links"].items()},
            "worst_max_hull_to_surface_mm": worst,
            "parts_over_threshold": sorted(n for n, m in man_parts.items() if m["over_threshold"]),
            "worst_max_hull_outside_link_mm": worst_link,
        },
        "link_checks": link_checks,
        "parts": man_parts,
    }
    changed = write_if_changed(os.path.join(OUT, "collision.json"), json.dumps(collision, sort_keys=True) + "\n")
    # seconds vary from run to run: keep the previous manifest when nothing else changed
    stable = json.loads(json.dumps(manifest))
    if prev_manifest:
        a = json.loads(json.dumps(prev_manifest))
        for d in (a, stable):
            for m in list(d.get("parts", {}).values()) + list(d.get("link_checks", {}).values()):
                m.pop("seconds", None)
        if a == stable and not changed:
            manifest = prev_manifest
    changed |= write_if_changed(os.path.join(OUT, "manifest.json"), json.dumps(manifest, indent=1, sort_keys=True) + "\n")

    obj_path = os.path.join(OUT, "check_home.obj")
    png = os.path.join(OUT, "check_home.png")
    if changed or not os.path.exists(obj_path):
        write_check_obj(obj_path, collision, {k: _scale_frame(f) for k, f in frames_home.items()},
                        os.path.join(OUT, "visual"), part_links)
    if not args.no_render and os.path.exists(BLENDER) and (changed or not os.path.exists(png)):
        tmpd = tempfile.mkdtemp(prefix="cad_sync_render_")
        try:
            script = os.path.join(tmpd, "render.py")
            with open(script, "w") as f:
                f.write(RENDER)
            t = time.time()
            r = subprocess.run([BLENDER, "-b", "--factory-startup", "-P", script, "--", obj_path, png,
                                os.path.join(OUT, "check_home_hand.png")],
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=900)
            ok = os.path.exists(png) and r.returncode == 0
            print("check render %s in %.0f s" % ("written" if ok else "FAILED", time.time() - t))
            if not ok:
                print(r.stdout[-2000:])
        finally:
            shutil.rmtree(tmpd, ignore_errors=True)

    tot = manifest["totals"]
    print("TOTAL parts %d (%d redone, %d cached)  missing %d  hulls %d  worst %.2f mm  over threshold %d  %.0f s" % (
        tot["parts"], len(jobs), tot["parts"] - len(jobs), len(missing), tot["hulls"],
        tot["worst_max_hull_to_surface_mm"], len(tot["parts_over_threshold"]), time.time() - t_start))
    print("      worst hull outside its link %.2f mm" % tot["worst_max_hull_outside_link_mm"])


def _scale_frame(f):
    """Link frame (mm) as a 4x4 acting on metre coordinates."""
    g = f.copy()
    g[:3, 3] *= 1e-3
    return g


if __name__ == "__main__":
    main()
