"""Writes candidate/table.md, candidate/requests.md and cad_requests.md from results.json and
the per-case requests (requests.py). Usage:
report.py <fea dir> <requests json> <assembly sha256> [first.md]
first.md, when given, is the hand-written "First, in order" list of cad_requests.md (what the
CAD did on the last requests and what this run says); without it the list is the five weakest
stiff parts."""
import json, os, sys
fea, req_path, sha = sys.argv[1:4]
first = open(sys.argv[4]).read().rstrip('\n').split('\n') if len(sys.argv) > 4 else None
req = json.load(open(req_path))
res = json.load(open(os.path.join(fea, 'results.json')))
P = {p['name']: p for p in res['parts']}
f2 = lambda x: '-' if x is None else '%.2f' % x
stiff = sorted([n for n, p in req.items() if 'TPU' not in p['material'] and p['items']], key=lambda n: req[n]['min_sf'])
soft = sorted([n for n, p in req.items() if 'TPU' in p['material'] and p['items']], key=lambda n: req[n]['min_sf'])

# table.md
rows = ['| Part | Material | Min SF (all cases) | Governing case | Min SF (primary) | Worst voxel (primary) | Voxel mm | Fill | Refined cases |', '|---|---|---|---|---|---|---|---|---|']
real = [p for p in res['parts'] if p['status'] != 'skipped']
for p in sorted(real, key=lambda p: p.get('min_judged_safety_factor') if p.get('min_judged_safety_factor') is not None else 1e9):
    nref = sum(1 for c in p.get('cases', []) if c.get('submodels'))
    rows.append('| %s | %s | %s | %s | %s | %s | %.2f | %.2f | %d |' % (p['name'], p['material'], f2(p.get('min_judged_safety_factor')), p.get('governing_judged_case') or '-', f2(p.get('min_primary_safety_factor')), f2(p.get('min_primary_peak_safety_factor')), p['voxel_mm'], p['fill'], nref))
for p in res['parts']:
    if p['status'] == 'skipped':
        rows.append('| %s | - | - | skipped: %s | - | - | - | - | - |' % (p['name'], p.get('reason')))
open(os.path.join(fea, 'candidate', 'table.md'), 'w').write('\n'.join(rows) + '\n')

def lines(n, limit=None):
    out = []
    for it in req[n]['items'][:limit]:
        loc = '(%.0f, %.0f, %.0f)' % tuple(it['at'])
        site = (' at %s' % it['site']) if it['site'] and len(it['site']) < 40 else ''
        fine = ' (thin wall solved again at %.2f mm voxels; part grid %s)' % (it['fine_voxel'], f2(it['coarse_sf'])) if it.get('fine_voxel') else ''
        if it.get('unresolved_sf') is not None:
            fine += ' (unresolved: finer voxels read down to SF %.2f and do not converge, a sharp corner or the contact; round the corner or spread the load)' % it['unresolved_sf']
        peak = ' (critical distance; worst voxel %.2f)' % it['peak_sf'] if it.get('peak_sf') is not None else ''
        out.append('- %s [%s]: SF %.2f%s%s, %s, %.0f MPa at %s%s, local wall %s mm. Change: %s.' % (
            it['case'], it['kind'], it['sf'], peak, fine, it['mode'].replace('_', '-'), it['mpa'], loc, site, f2(it['wall_mm']).replace('-', 'n/a'), '; '.join(it['change'])))
    for c, why in req[n]['ill']:
        out.append('- %s: ILL POSED, not judged (%s).' % (c, why.split(':')[0] if 'rigid rotation' in why else why.split(': it is not')[0]))
    return out

head = '''From ViaForm's own stress tests (`viaform-fea --auto --json`, see README.md in this folder), run
on the CAD CANDIDATE `docs/handkit/cad/assembly.json` sha256
`%s` (parts read from a copy of that export). Target: SF 2 on every case (SPEC 4T).
Load model VF-4: every tendon site loads its contact on the real surface (a cord bending at a
site is a pressure over the arc of a drum tangent to both legs and touching the surface; a
tendon end is its knot on a patch of the cord width), drums and bought pins as before, joints
`carried_by` a pin load that pin's bore, screw preload reacted on the clamped face (the head on
a ring round the hole, not on a notch or a pocket beside it), no nearest-node fallback (a load
that finds no surface fails its case as ill posed). A case under SF 3 whose critical point sits
in a wall thinner than 6 voxels is solved again in a cube round that point at two finer voxels
(force-driven submodel, README "Thin walls"); when the two agree within 10 %% the line gives the
fine voxel and the part-grid figure, when they do not the part-grid figure stands and the line
says how low the fine grids read (unresolved: the stress there depends on the voxel).

How each change is sized: the local wall is the shape diameter of the STL at the critical
point (median chord over a 60 deg cone about the inward normal); a wall in bending is scaled by
sqrt(2 / SF), a bore wall or a boss by 2 / SF, a cord edge radius by 2 / SF (pressure T / (R w)).
These are first sizes to rerun, not a proof; where the scaling passes 4 mm more wall the line
says a wall alone does not reach SF 2. Locations are in the part's print frame (its STL), mm;
`candidate/<part>.png` rings the critical point (its colours are the part-grid field).
''' % sha

o = ['# HandKit CANDIDATE: parts still under safety factor 2 (requests to the CAD workstream)', '', head]
o.append('Result: %d of %d entries (the parts and the frame joint) are under SF 2 in some case, %d in a primary case (a tendon at its sites, a pin along the part, a screw preload). %d cases are ill posed and not judged. Passing: %s.' % (
    res['parts_under_target_judged'], res['parts_checked'], res['parts_under_target_primary'], res['ill_posed_cases'],
    ', '.join('%s (%.2f)' % (p['name'], p['min_judged_safety_factor']) for p in res['parts'] if p.get('min_judged_safety_factor') is not None and p['min_judged_safety_factor'] >= 2) or 'none'))
o.append('')
o.append('## First, in order')
o.append('')
if first:
    o += first
else:
    for i, n in enumerate(stiff[:5]):
        it = req[n]['items'][0]
        o.append('%d. %s (SF %.2f, %s): %s.' % (i + 1, n, it['sf'], it['case'], '; '.join(it['change'])))
o.append('')
o.append('## TPU pads and skins (a separate line)')
o.append('')
o.append('These are not stiff-part safety factors: a TPU 95A pad under the 150 g ball, the tennis ball or a 1 m fall is a strain screen of a material that yields and recovers, and its SF against a PETG-style strength says little. Under 2: %s. They need a strain check against the TPU elongation limit (or a drop test on the pad coupon), not a CAD change from these figures.' % (', '.join('%s %.2f' % (n, req[n]['min_sf']) for n in soft) or 'none'))
o.append('')
o.append('## Per part (stiff parts, worst first)')
for n in stiff:
    p = P.get(n, {})
    o.append('')
    o.append('### %s (%s), min SF %.2f, primary %s' % (n, req[n]['material'], req[n]['min_sf'], f2(p.get('min_primary_safety_factor'))))
    o.append('')
    o += lines(n, 6)
open(os.path.join(fea, 'cad_requests.md'), 'w').write('\n'.join(o) + '\n')

o = ['# Every case under SF 2, with its sized change', '', head]
for n in stiff + soft:
    o.append('### %s (%s), min SF %.2f%s' % (n, req[n]['material'], req[n]['min_sf'], ', TPU: strain screen (see cad_requests.md)' if n in soft else ''))
    o.append('')
    o += lines(n)
    o.append('')
open(os.path.join(fea, 'candidate', 'requests.md'), 'w').write('\n'.join(o))
print('stiff under 2:', len(stiff), 'soft:', len(soft))
