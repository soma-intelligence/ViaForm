"""Merges the CLI summaries of parallel runs (one results.json per group) into one, in the
order of the first, and copies each part's report and images into the candidate folder.
Usage: merge.py <candidate dir> <group out dir>..."""
import json, os, shutil, sys
cand, groups = sys.argv[1], sys.argv[2:]
entries, head = [], None
for g in groups:
    r = json.load(open(os.path.join(g, 'results.json')))
    head = head or r
    for e in r['parts']:
        if not any(x['name'] == e['name'] for x in entries):
            entries.append(e)
    for f in os.listdir(g):
        if f != 'results.json':
            shutil.copy2(os.path.join(g, f), os.path.join(cand, f))
codes = [1 if e.get('status') == 'fail' else 3 if e.get('status') == 'error' else 0 for e in entries]
out = {k: v for k, v in head.items() if k not in ('parts', 'exit_code', 'passed', 'worst')}
out['exit_code'] = max(codes or [0])
out['passed'] = out['exit_code'] == 0
ranked = sorted(((e['name'], e['min_safety_factor']) for e in entries if e.get('min_safety_factor') is not None), key=lambda t: t[1])
out['worst'] = [{'part': n, 'safety_factor': sf} for n, sf in ranked[:10]]
out['parts'] = entries
json.dump(out, open(os.path.join(cand, 'results.json'), 'w'), indent=2)
print(len(entries), 'entries, exit', out['exit_code'])
