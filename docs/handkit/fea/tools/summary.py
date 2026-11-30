"""Builds docs/handkit/fea/results.json from the CLI's per-part reports in candidate/.
Usage: summary.py <fea dir> <label> <assembly sha256>"""
import json, sys, os, re
root, label, sha = sys.argv[1], sys.argv[2], sys.argv[3]
cand = os.path.join(root, 'candidate')
cli = json.load(open(os.path.join(cand, 'results.json')))

def kind(name):
    n = name.lower()
    if re.search(r'ball|drop|fall|impact|hit', n):
        return 'impact'
    if 'bearing across' in n or n.startswith('press'):
        return 'bending'
    return 'primary'

parts = []
for e in cli['parts']:
    name = e['name']
    if e.get('status') == 'skipped':
        parts.append({'name': name, 'status': 'skipped', 'material': None, 'reason': e.get('reason')})
        continue
    rp = os.path.join(cand, name + '.json')
    if not os.path.exists(rp):
        parts.append({'name': name, 'status': e.get('status'), 'material': e.get('material'), 'error': e.get('error')})
        continue
    r = json.load(open(rp))
    cases = []
    for c in r['cases']:
        cases.append({'case': c['name'], 'kind': kind(c['name']), 'max_von_mises_mpa': round(c['max_von_mises'], 2), 'max_von_mises_raw_mpa': round(c['max_von_mises_raw'], 2),
                      'interlayer_index': round(c['max_interlayer'], 3), 'safety_factor': round(c['safety_factor'], 3),
                      'peak_safety_factor': round(c['peak_safety_factor'], 3) if c.get('peak_safety_factor') else None,
                      'critical_distance_mm': c.get('critical_distance') or None, 'mode': c['mode'],
                      'location_mm': [round(x, 1) for x in c['critical_at']], 'max_displacement_mm': round(c['max_displacement'], 3),
                      'displacement_at_mm': [round(x, 1) for x in c['displacement_at']], 'rigid_share': round(c.get('rigid_share', 0), 3),
                      'pivot_share': round(c.get('pivot_share', 0), 3), 'ill_posed': c.get('ill_posed'),
                      'coarse_safety_factor': round(c['coarse_safety_factor'], 3) if c.get('coarse_safety_factor') is not None else None,
                      'refine_note': c.get('refine_note'),
                      'submodels': [{'voxel_mm': round(x['voxel'], 3), 'center_mm': [round(v, 1) for v in x['center']], 'half_mm': round(x['half'], 2), 'wall_mm': round(x['wall_mm'], 2), 'wall_voxels': round(x['wall_voxels'], 2),
                                     'coarse_safety_factor': round(x['coarse_safety_factor'], 3), 'safety_factor': round(x['safety_factor'], 3),
                                     'peak_safety_factor': round(x['peak_safety_factor'], 3) if x.get('peak_safety_factor') else None,
                                     'finer_voxel_mm': round(x['finer_voxel'], 3) if x.get('finer_voxel') else None, 'finer_safety_factor': round(x['finer_safety_factor'], 3) if x.get('finer_safety_factor') else None,
                                     'converged': x.get('converged')} for x in c.get('submodels', [])]})
    judged = [c for c in cases if not c['ill_posed']]
    prim = [c for c in judged if c['kind'] == 'primary']
    gp = min(prim, key=lambda c: c['safety_factor']) if prim else None
    gj = min(judged, key=lambda c: c['safety_factor']) if judged else None
    parts.append({'name': name, 'status': e.get('status'), 'material': r['material'], 'min_safety_factor': round(r['min_safety_factor'], 3), 'governing_case': r['governing_case'],
                  'min_judged_safety_factor': gj['safety_factor'] if gj else None, 'governing_judged_case': gj['case'] if gj else None,
                  'min_primary_safety_factor': gp['safety_factor'] if gp else None, 'governing_primary_case': gp['case'] if gp else None,
                  'min_primary_peak_safety_factor': min([c['peak_safety_factor'] or c['safety_factor'] for c in prim]) if prim else None,
                  'ill_posed_cases': [c['case'] for c in cases if c['ill_posed']], 'voxel_mm': r['voxel'], 'elements': r['elements'], 'fill': round(r['fill'], 3),
                  'seconds': round(r['seconds'], 1), 'cases': cases, 'images': ['candidate/%s.png' % name, 'candidate/%s_von_mises.png' % name], 'report': 'candidate/%s.json' % name})
real = [p for p in parts if p['status'] != 'skipped']
under = lambda key: sum(1 for p in real if p.get(key) is not None and p[key] < 2.0)
out = {'tool': 'viaform-fea', 'schema': 1, 'label': label, 'run': 'candidate', 'assembly_sha256': sha,
       'command': 'docs/handkit/fea/tools/run.sh (viaform-fea assembly.json --auto --json --params docs/handkit/fea/handkit_params.json)',
       'safety_target': 2.0, 'parts_checked': len(real), 'parts_under_target': under('min_safety_factor'),
       'parts_under_target_judged': under('min_judged_safety_factor'), 'parts_under_target_primary': under('min_primary_safety_factor'),
       'ill_posed_cases': sum(len(p.get('ill_posed_cases', [])) for p in parts),
       'case_kinds': {'primary': 'tendon pulls at every site (home and power grasp), joint pin bearing along the part, joint torques at stall, screw preload: what the actuators and fasteners really put on the part',
                      'bending': 'pin bearing across the part and presses: bending about a bonded pin (conservative, see README)',
                      'impact': "balls, drops, falls, the CAD's drop study: quasi-static peak force, part held at its pins and tendon ends (rule 1d)"},
       'parts': parts}
json.dump(out, open(os.path.join(root, 'results.json'), 'w'), indent=1)
print(out['parts_checked'], out['parts_under_target'], out['parts_under_target_judged'], out['parts_under_target_primary'], out['ill_posed_cases'])
