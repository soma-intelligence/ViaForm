"""Per-part CAD requests from a viaform-fea run: for every judged case under SF 2, the site
nearest the critical point, the local wall (shortest chord through the material there, from
the STL) and a concrete change sized from the SF: a wall in bending scales the stress as
1 / t^2 (t_new = t sqrt(2 / SF)), a bearing or a boss as 1 / t (t_new = t 2 / SF), a cord on
an edge as 1 / R (R_new = R 2 / SF). A case the solver refined (thin wall, submodel) carries
its fine voxel and its coarse figure. Usage: requests.py <candidate dir> <parts dir> <out json>"""
import json, os, re, sys, math, glob
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wall as W

cand, parts_dir, out = sys.argv[1:4]
TARGET = 2.0

def kind(n):
    n = n.lower()
    if re.search(r'ball|drop|fall|impact|hit', n): return 'impact'
    if 'bearing across' in n or n.startswith('press'): return 'bending'
    return 'primary'

def up(x, step=0.5):
    return math.ceil(x / step - 1e-9) * step

def pts(text):
    return [[float(v) for v in m.groups()] for m in re.finditer(r'\((-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\)', text)]

def d(a, b):
    return math.dist(a, b)

res = {}
for f in sorted(glob.glob(os.path.join(cand, '*.json'))):
    name = os.path.basename(f)[:-5]
    if name == 'results.json' or name == 'results':
        continue
    r = json.load(open(f))
    stl = os.path.join(parts_dir, name + '.stl')
    if name.startswith('joint_'):
        stl = os.path.join(parts_dir, name.split('_on_')[0][len('joint_'):] + '.stl')
    tris = W.load_stl(stl) if os.path.exists(stl) else None
    soft = 'TPU' in r['material']
    items = []
    seen = set()
    for c in sorted(r['cases'], key=lambda c: c['safety_factor']):
        if c['ill_posed'] or c['safety_factor'] >= TARGET:
            continue
        k = kind(c['name'])
        p = c['critical_at']
        loads = [i for i in r['inferred'] if i['case'] == c['name'] and i['kind'] == 'load']
        # the load nearest the critical point
        best = None
        for i in loads:
            for q in pts(i['what'])[:2]:
                dd = d(p, q)
                if best is None or dd < best[0]:
                    best = (dd, i['what'])
        site = None
        if best:
            m = re.match(r'(\S+(?: branch \d)?) at (\S+):', best[1])
            site = m.group(2) if m else best[1].split(':')[0][:60]
        key = (k, site if site else c['name'], round(p[0]), round(p[1]), round(p[2]))
        if any(s[1] == key[1] and d([s[2], s[3], s[4]], p) < 4 for s in seen):
            continue
        seen.add(key)
        t = W.sdf(tris, p) if tris is not None else None
        sf = c['safety_factor']
        what = best[1] if best else ''
        mr = re.search(r'radius ([\d.]+) mm from the surface', what)
        change = []
        def grow(t, power):
            tn = up(max(t * (TARGET / sf) ** power, 1.2))
            if t < 0.6:
                return 'a sliver %.1f mm thick at the critical point: fill it, %.1f mm at least' % (t, tn)
            if tn > t + 4.0:
                return 'wall %.1f mm: a wall alone does not reach SF 2 here (it would take %.1f mm)' % (t, tn)
            return 'wall %.1f to %.1f mm' % (t, tn)
        if soft:
            change.append('TPU: impact strain screen, not a stiff-part SF (see the pads line)')
        elif 'preload' in c['name']:
            mm = re.search(r'([\d.]+) N preload, hole at \(([^)]*)\) along \(([^)]*)\) \(([\d.]+) mm, wall radius ([\d.]+) mm', what)
            F = float(mm.group(1)) if mm else 300.0
            bw = None
            if mm and tris is not None:
                bw = W.boss_wall(tris, [float(x) for x in mm.group(2).split(',')], [float(x) for x in mm.group(3).split(',')], float(mm.group(4)))
            site = c['name'].replace(' preload', '')
            if bw:
                rh, wl, op = bw
                tn = up(max(wl * TARGET / sf, 2.0))
                if op > 0.25:
                    change.append('the boss is open on %d %% of its turn (the hole or its counterbore, %.1f mm across, breaks into a pocket or the outside; %.1f mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD %.1f mm) and rerun' % (round(100 * op), 2 * rh, wl, 2 * rh + 5.0))
                elif tn > wl + 4.0:
                    change.append('boss wall %.1f mm: a wall alone does not reach SF 2 (it would take %.1f mm)' % (wl, tn))
                else:
                    change.append('boss wall %.1f to %.1f mm (boss OD %.1f mm round the %.1f mm hole)' % (wl, tn, 2 * (rh + tn), 2 * rh))
            change.append('or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or %.0f N of preload (from %.0f) in the torque spec' % (F * sf / TARGET, F))
        elif 'bearing' in c['name'] or 'bought pin' in what:
            if t is not None:
                change.append(grow(t, 1.0).replace('wall', 'wall round the bore', 1) + '; or a pressed bronze or steel bushing')
        elif mr and float(mr.group(1)) <= 1.05:
            R = float(mr.group(1))
            change.append('round the edge the cord turns on at %s to R %.1f mm (now sharp: R %.1f, the cord radius)' % (site, min(up(R * TARGET / sf), 6.0), R))
            if t is not None:
                change.append(grow(t, 0.5) + ' under it')
            if sf < 0.5:
                change.append('or a steel eyelet or sleeve at the site')
        elif 'knot' in what:
            if t is not None:
                change.append(grow(t, 0.5).replace('wall', 'face under the knot', 1) + '; or a crimp seat with a washer')
        else:
            if t is not None:
                change.append(grow(t, 0.5) + ' at the critical point, or a rib along the load')
            if sf < 0.5 and k != 'impact' and site:
                change.append('or a steel eyelet or sleeve at %s' % site)
        if c['mode'] == 'interlayer' and not soft:
            change.append('the load opens the layers: turn the part on the bed so it runs along them')
        sub = c.get('submodels') or []
        used = [x for x in sub if x.get('converged') is not False]
        fine = min(used, key=lambda x: x['safety_factor']) if used else None
        # Cubes that did not converge: the fine grids read lower than the part grid there and
        # keep falling with the voxel (a sharp corner or the cord's contact), unresolved.
        loose = [x for x in sub if x.get('converged') is False]
        low = min([min(x['safety_factor'], x.get('finer_safety_factor') or 1e9) for x in loose] or [None]) if loose else None
        items.append({'case': c['name'], 'kind': k, 'sf': round(sf, 2), 'peak_sf': round(c['peak_safety_factor'], 2) if c.get('peak_safety_factor') and c.get('critical_distance') else None, 'mode': c['mode'], 'mpa': round(c['max_von_mises'], 1), 'at': [round(x, 1) for x in p], 'site': site, 'wall_mm': round(t, 2) if t else None, 'change': change,
                      'coarse_sf': round(c['coarse_safety_factor'], 2) if c.get('coarse_safety_factor') is not None else None, 'fine_voxel': round(fine['voxel'], 3) if fine else None,
                      'unresolved_sf': round(low, 2) if low is not None and low < sf else None})
    ill = [(c['name'], c['ill_posed']) for c in r['cases'] if c['ill_posed']]
    res[name] = {'material': r['material'], 'min_sf': round(min([c['safety_factor'] for c in r['cases'] if not c['ill_posed']] or [999]), 2), 'items': items, 'ill': ill}
json.dump(res, open(out, 'w'), indent=1)
print(len(res))
