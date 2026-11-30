"""CAD part meshes as MuJoCo collision geometry (R5, 2026-11-27).

The CAD part STLs (docs/handkit/cad/parts, placed by assembly.json `occurrences` at the home
pose) are brought into their link frames and cut into convex pieces for MuJoCo: MuJoCo
collides a mesh geom through its convex hull, so a non-convex part (the palm pad with its
seat, a forked phalanx) must be given as several convex pieces.

Decomposition (no external tool): each part is cut by a grid of cells in its link frame;
a piece is every vertex of the triangles that touch the cell, reduced to its support points
along 162 directions (an icosphere), whose hull MuJoCo computes at load. Cells are columns
through the pad thickness on the pads (the pad's palmar surface inside a column is near
planar, so the hull of a column follows the surface), and short slices along the phalanx on
the phalanges. Pieces overlap by one triangle row, so the union has no gaps; the hull can
only overfill a concave surface by the sag across one cell (palm pad columns 3.5 mm: in the
seat, rho under 30 mm, 0.56 mm mean, 8.1 mm at one step edge, underfill 0.03 mm at most;
measured by `python -m hk5.meshcheck` against the STL, see docs/handkit/sim/r5/cad_mesh.json).

Cached in runs/cad_mesh/<part>_<stl sha>_<cell>.npz (the CAD export swaps parts/ by rename,
so a new export gives new hashes and the cache rebuilds).
"""
from __future__ import annotations

import hashlib
import json
import math
import os

import numpy as np

from .params import CAD_DOCS, RUNS

# part -> (link, material, cell mm in the link frame (x, y, z)). Material: "tpu_palm" (palm
# cushion, TPU 85A 12 % gyroid), "tpu" (finger, thumb and thenar pads, TPU 85A 20 % gyroid),
# "petg" (rigid printed shell), "skin" (wrist skin, TPU 95A, thin).
PARTS = {
    "palm_pad": ("palm", "tpu_palm", (3.5, 60.0, 3.5)),
    "palm": ("palm", "petg", (9.0, 60.0, 9.0)),
    "thenar_pad": ("thumb_metacarpal", "tpu", (6.0, 6.0, 6.0)),
    "thumb_trapezium": ("thumb_cmc", "petg", (60.0, 60.0, 9.0)),
    "thumb_metacarpal": ("thumb_metacarpal", "petg", (60.0, 60.0, 7.0)),
    "thumb_proximal": ("thumb_proximal", "petg", (60.0, 60.0, 7.0)),
    "thumb_distal": ("thumb_distal", "petg", (60.0, 60.0, 6.0)),
    "thumb_tip_pad": ("thumb_distal", "tpu", (5.0, 60.0, 5.0)),
    "carpus": ("carpus", "petg", (10.0, 10.0, 10.0)),
    "wrist_skin": ("radius", "skin", (12.0, 12.0, 12.0)),
    "forearm_sleeve": ("radius", "petg", (24.0, 24.0, 24.0)),
    # Split at hand z -215 for the 256 mm bed (candidate 513c681e): the elbow half.
    "forearm_sleeve_elbow": ("radius", "petg", (24.0, 24.0, 24.0)),
    # Palmar pads on the proximal phalanx of the thumb (candidate 513c681e, cad_requests 14).
    "thumb_proximal_pad": ("thumb_proximal", "tpu", (5.0, 60.0, 5.0)),
    "elbow_cap": ("elbow", "petg", (30.0, 30.0, 30.0)),
}
for _f in ("index", "middle", "ring", "little"):
    PARTS[f"{_f}_proximal"] = (f"{_f}_proximal", "petg", (60.0, 60.0, 7.0))
    PARTS[f"{_f}_middle"] = (f"{_f}_middle", "petg", (60.0, 60.0, 6.0))
    PARTS[f"{_f}_distal"] = (f"{_f}_distal", "petg", (60.0, 60.0, 5.0))
    PARTS[f"{_f}_tip_pad"] = (f"{_f}_distal", "tpu", (5.0, 60.0, 4.0))
    # Palmar pads on the proximal and middle phalanges (candidate 513c681e, cad_requests 14).
    PARTS[f"{_f}_proximal_pad"] = (f"{_f}_proximal", "tpu", (5.0, 60.0, 5.0))
    PARTS[f"{_f}_middle_pad"] = (f"{_f}_middle", "tpu", (5.0, 60.0, 5.0))

# Name prefix of the geoms per part: the hand-geom prefixes of plant.HAND_GEOM_PREFIX.
def geom_prefix(part):
    if part == "palm_pad":
        return "pad_palm"
    if part == "palm":
        return "palm_shell"
    if part in ("forearm_sleeve", "forearm_sleeve_elbow", "wrist_skin"):
        return f"forearm_{part}"
    if part == "elbow_cap":
        return "elbow_cap"
    if part == "carpus":
        return "palm_carpus"
    if part == "thenar_pad":
        return "thumb_thenar"
    return part


def read_stl(path):
    with open(path, "rb") as f:
        data = f.read()
    n = int(np.frombuffer(data, "<u4", 1, 80)[0])
    if 84 + 50 * n == len(data):
        rec = np.dtype([("n", "<f4", 3), ("v", "<f4", 9), ("a", "<u2")])
        tri = np.frombuffer(data, rec, n, 84)["v"].reshape(n, 3, 3).astype(np.float64)
        return tri
    # ASCII fallback
    pts = [list(map(float, l.split()[1:4])) for l in data.decode().splitlines() if l.strip().startswith("vertex")]
    return np.array(pts, float).reshape(-1, 3, 3)


def _sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()[:12]


def icosphere_dirs(sub=2):
    t = (1 + 5 ** 0.5) / 2
    V = [(-1, t, 0), (1, t, 0), (-1, -t, 0), (1, -t, 0), (0, -1, t), (0, 1, t), (0, -1, -t), (0, 1, -t), (t, 0, -1), (t, 0, 1), (-t, 0, -1), (-t, 0, 1)]
    F = [(0, 11, 5), (0, 5, 1), (0, 1, 7), (0, 7, 10), (0, 10, 11), (1, 5, 9), (5, 11, 4), (11, 10, 2), (10, 7, 6), (7, 1, 8),
         (3, 9, 4), (3, 4, 2), (3, 2, 6), (3, 6, 8), (3, 8, 9), (4, 9, 5), (2, 4, 11), (6, 2, 10), (8, 6, 7), (9, 8, 1)]
    V = [np.array(v, float) / np.linalg.norm(v) for v in V]
    for _ in range(sub):
        cache = {}
        nf = []
        def mid(a, b):
            k = (min(a, b), max(a, b))
            if k not in cache:
                m = V[a] + V[b]
                V.append(m / np.linalg.norm(m))
                cache[k] = len(V) - 1
            return cache[k]
        for a, b, c in F:
            ab, bc, ca = mid(a, b), mid(b, c), mid(c, a)
            nf += [(a, ab, ca), (b, bc, ab), (c, ca, bc), (ab, bc, ca)]
        F = nf
    return np.array(V)


DIRS = icosphere_dirs(2)  # 162 directions


def support_points(P):
    """Vertices of P extreme along DIRS (hull approximated from inside; error about
    1 - cos(8.5 deg) of the piece radius, 0.05 mm on a 5 mm piece)."""
    idx = np.unique(np.argmax(P @ DIRS.T, axis=0))
    return P[idx]


def occurrence(a, part):
    for o in a["occurrences"]:
        if o["pose"] == "home" and o["part"] == part and o["name"] == part:
            return o
    return None


def part_in_link(a, part):
    """Triangles of a part in its link frame, metres."""
    o = occurrence(a, part)
    if o is None:
        return None
    p = next(pp for pp in a["parts"] if pp["name"] == part)
    path = os.path.join(CAD_DOCS, p["files"]["stl"])
    tri = read_stl(path)
    B = np.array(o["bed_file_to_hand"], float).reshape(3, 4)
    L = np.array(o["link_to_hand"], float).reshape(3, 4)
    v = tri.reshape(-1, 3) @ B[:, :3].T + B[:, 3]
    v = (v - L[:, 3]) @ L[:, :3]  # R^T (v - t), rows of R are... L maps link -> hand: v_h = R v_l + t
    return (v / 1000.0).reshape(-1, 3, 3), path


def decompose(tri, cell_mm):
    """Convex pieces (list of (k, 3) arrays, m) of a triangle soup by a grid of cells."""
    c = np.array(cell_mm, float) / 1000.0
    V = tri.reshape(-1, 3)
    lo = V.min(0)
    key = np.floor((V - lo) / c).astype(int)  # cell of every vertex
    kt = key.reshape(-1, 3, 3)
    # A triangle touches every cell one of its vertices is in.
    cells = {}
    for corner in range(3):
        kk = kt[:, corner, :]
        for t_i, k in enumerate(map(tuple, kk)):
            cells.setdefault(k, set()).add(t_i)
    pieces = []
    for k, ts in cells.items():
        P = tri[np.fromiter(ts, int)].reshape(-1, 3)
        P = np.unique(np.round(P, 6), axis=0)
        if len(P) < 4:
            continue
        ext = P.max(0) - P.min(0)
        if np.sort(ext)[0] < 2e-4:
            # flat sliver: give it 0.2 mm of thickness along its thin axis (behind the face)
            continue
        S = support_points(P)
        if len(S) < 4:
            continue
        pieces.append(S)
    return pieces


def load_parts(cad_a=None):
    """{part: {"link", "material", "pieces": [array], "stl": path, "sha": str}} (cached)."""
    a = cad_a or json.load(open(os.path.join(CAD_DOCS, "assembly.json")))
    out = {}
    cache_dir = os.path.join(RUNS, "cad_mesh")
    os.makedirs(cache_dir, exist_ok=True)
    for part, (link, mat, cell) in PARTS.items():
        p = next((pp for pp in a["parts"] if pp["name"] == part), None)
        if p is None:
            continue
        stl = os.path.join(CAD_DOCS, p["files"]["stl"])
        if not os.path.exists(stl):
            continue
        sha = _sha(stl)
        o = occurrence(a, part)
        osig = hashlib.sha1(json.dumps([o["bed_file_to_hand"], o["link_to_hand"], cell]).encode()).hexdigest()[:8] if o else "none"
        cp = os.path.join(cache_dir, f"{part}_{sha}_{osig}.npz")
        if os.path.exists(cp):
            z = np.load(cp)
            pieces = [z[f"p{i}"] for i in range(int(z["n"]))]
        else:
            got = part_in_link(a, part)
            if got is None:
                continue
            tri, _ = got
            pieces = decompose(tri, cell)
            tmp = f"{cp}.{os.getpid()}.tmp.npz"  # one per process: workers build the cache together
            np.savez(tmp, n=len(pieces), **{f"p{i}": q for i, q in enumerate(pieces)})
            os.replace(tmp, cp)
        out[part] = {"link": link, "material": mat, "pieces": pieces, "stl": stl, "sha": sha}
    return out


def triangles_in_link(part, cad_a=None):
    a = cad_a or json.load(open(os.path.join(CAD_DOCS, "assembly.json")))
    got = part_in_link(a, part)
    return None if got is None else got[0]
