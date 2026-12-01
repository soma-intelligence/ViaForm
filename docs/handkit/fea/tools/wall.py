"""Local wall thickness of a closed STL at a point: the shortest chord through the material
that holds the point (or the nearest material within 0.6 mm), over 162 directions."""
import numpy as np, struct, sys, math

def load_stl(path):
    b = open(path, 'rb').read()
    if b[:5] == b'solid' and b'facet' in b[:400]:
        v = [list(map(float, l.split()[1:4])) for l in b.decode(errors='ignore').splitlines() if l.strip().startswith('vertex')]
        return np.array(v).reshape(-1, 3, 3)
    n = struct.unpack('<I', b[80:84])[0]
    a = np.frombuffer(b[84:84 + 50 * n], dtype=np.dtype([('n', '<f4', 3), ('v', '<f4', (3, 3)), ('a', '<u2')]))
    return a['v'].astype(np.float64)

def dirs(n=324):
    i = np.arange(n) + 0.5
    phi = np.arccos(1 - 2 * i / n); th = np.pi * (1 + 5 ** 0.5) * i
    d = np.stack([np.cos(th) * np.sin(phi), np.sin(th) * np.sin(phi), np.cos(phi)], 1)
    return d[d[:, 2] >= 0]  # a line both ways: half the sphere

def hits(tris, p, d):
    np.seterr(all="ignore")
    v0, e1, e2 = tris[:, 0], tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0]
    h = np.cross(d, e2); a = (e1 * h).sum(1)
    ok = np.abs(a) > 1e-12
    f = np.where(ok, 1.0 / np.where(ok, a, 1), 0)
    s = p - v0; u = f * (s * h).sum(1)
    q = np.cross(s, e1); w = f * (q @ d)
    t = f * (e2 * q).sum(1)
    m = ok & (u >= 0) & (w >= 0) & (u + w <= 1)
    return np.sort(t[m])

def wall(tris, p, near=0.6):
    p = np.asarray(p, float)
    lo = p - 40; hi = p + 40
    keep = np.all((tris.max(1) >= lo) & (tris.min(1) <= hi), 1)
    t = tris[keep]
    best = None
    for d in dirs():
        ts = hits(t, p, d)
        if len(ts) < 2:
            continue
        # material intervals: pairs of hits (closed mesh, parity)
        for k in range(0, len(ts) - 1, 2):
            a, b = ts[k], ts[k + 1]
            if a - near <= 0 <= b + near:
                c = b - a
                if best is None or c < best:
                    best = c
    return best

if __name__ == '__main__':
    tris = load_stl(sys.argv[1])
    print(wall(tris, [float(x) for x in sys.argv[2:5]]))

def sdf(tris, p, cone_deg=60.0):
    """Shape diameter at a surface point: median distance to the opposite surface over rays in
    a cone about the inward normal of the nearest triangle (the usual local thickness)."""
    np.seterr(all="ignore")
    p = np.asarray(p, float)
    keep = np.all((tris.max(1) >= p - 40) & (tris.min(1) <= p + 40), 1)
    t = tris[keep]
    if len(t) == 0:
        return None
    c = t.mean(1)
    near = np.argsort(((c - p) ** 2).sum(1))[:12]
    n = np.cross(t[near, 1] - t[near, 0], t[near, 2] - t[near, 0])
    n = n / np.linalg.norm(n, axis=1, keepdims=True)
    n = n.mean(0); n /= np.linalg.norm(n)
    q = t[near[0]].mean(0)  # a point on the surface by p
    # which way is inside: parity along an arbitrary ray from just off the surface
    def inside(x):
        ts = hits(t, x, np.array([0.3713, 0.5571, 0.7428]))
        return (ts > 0).sum() % 2 == 1
    if inside(q + 0.05 * n):
        n = -n
    start = q - 0.02 * n
    out = []
    for d in dirs(600):
        for dd in (d, -d):
            if np.dot(dd, -n) < math.cos(math.radians(cone_deg)):
                continue
            ts = hits(t, start, dd)
            ts = ts[ts > 1e-3]
            if len(ts):
                out.append(ts[0])
    return float(np.median(out)) if out else None

def boss_wall(tris, base, axis, length, n_ang=24):
    """The boss round a hole: from the hole's axis outward at stations along it, the hole wall
    is the first entry into material, the boss's outside the next exit. Returns (hole radius,
    thinnest wall, share of the turn open: no material within 1 mm of the hole), medians over
    the stations, or None when no station meets material."""
    np.seterr(all="ignore")
    a = np.asarray(axis, float); a /= np.linalg.norm(a)
    b = np.asarray(base, float)
    keep = np.all((tris.max(1) >= np.minimum(b, b + a * length) - 30) & (tris.min(1) <= np.maximum(b, b + a * length) + 30), 1)
    t = tris[keep]
    u = np.cross(a, [1.0, 0, 0] if abs(a[0]) < 0.9 else [0, 1.0, 0]); u /= np.linalg.norm(u)
    v = np.cross(a, u)
    rows = []
    for s in np.linspace(0.05 * length, 0.95 * length, 10):
        o = b + a * s
        firsts, walls = [], []
        for th in np.linspace(0, 2 * np.pi, n_ang, endpoint=False):
            d = math.cos(th) * u + math.sin(th) * v
            ts = hits(t, o, d)
            ts = ts[ts > 0.3]
            if len(ts) >= 2:
                firsts.append(ts[0]); walls.append(ts[1] - ts[0])
            else:
                firsts.append(1e9); walls.append(0.0)
        f = np.array(firsts)
        if not np.isfinite(f).any() or f.min() > 20:
            continue
        rh = float(np.min(f))
        closed = f <= rh + 1.0
        if closed.sum() == 0:
            continue
        rows.append((rh, float(np.array(walls)[closed].min()), 1.0 - closed.mean()))
    # Only the stations where the material rings the hole (closed on half the turn or more)
    # are the boss: a station with material on one side only is a pocket or a notch the screw
    # passes (a bought plate's pocket, the other part's boss), as the FEA reads it.
    rows = [r for r in rows if r[2] <= 0.5]
    if not rows:
        return None
    rows = np.array(rows)
    return tuple(float(x) for x in np.median(rows, 0))
