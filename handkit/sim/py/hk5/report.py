"""Evaluation report: per-condition bins, failures with causes, timing against the human catch
numbers (human.py), penetration and gap statistics. Reads runs/eval/<name>/c_*.jsonl and
writes docs/handkit/sim/r5/eval_<name>.json plus SVG plots (hand-written SVG, no plotting
library).

    python -m hk5.report <name>
"""
from __future__ import annotations

import glob
import json
import os
import sys

import numpy as np

from .human import HUMAN
from .params import DOCS, RUNS

BINS = {
    "D_mm": ("D", 1000.0, [40, 50, 60, 70, 80, 90, 100]),
    "mass_g": ("mass", 1000.0, [2, 5, 10, 20, 50, 100, 150]),
    "speed_m_s": ("speed", 1.0, [2, 3, 4, 5, 6, 7, 8, 9]),
    "spin_rps": ("spin_rps", 1.0, [0, 5, 10, 15, 20, 25, 30]),
    "restitution": ("e_ball", 1.0, [0.3, 0.45, 0.6, 0.75, 0.9]),
    "friction": ("mu", 1.0, [0.3, 0.5, 0.7, 0.9, 1.2]),
    "latency_ms": ("latency", 1000.0, [20, 30, 40, 50, 60]),
    "cone_deg": ("cone_deg", 1.0, [0, 10, 20, 30]),
    "strength_min": ("strength_min", 1.0, [0.8, 0.9, 1.0, 1.1, 1.2]),
    "k_tendon": ("k_tendon", 1.0, [0.8, 0.9, 1.0, 1.1, 1.2]),
}


def load(name):
    rows = []
    for f in sorted(glob.glob(os.path.join(RUNS, "eval", name, "c_*.jsonl"))):
        rows += [json.loads(x) for x in open(f)]
    return rows


def bin_table(rows):
    out = {}
    for key, (field, scale, edges) in BINS.items():
        v = np.array([r["throw"][field] * scale for r in rows])
        s = np.array([r["success"] for r in rows])
        tab = []
        for a, b in zip(edges[:-1], edges[1:]):
            m = (v >= a) & ((v < b) if b != edges[-1] else (v <= b + 1e-9))
            n = int(m.sum())
            tab.append({"lo": a, "hi": b, "n": n, "rate": float(s[m].mean()) if n else None})
        out[key] = tab
    return out


def stats(x):
    x = np.array([v for v in x if v is not None], float)
    if len(x) == 0:
        return None
    q = np.percentile(x, [5, 50, 95])
    return {"n": int(len(x)), "mean": float(x.mean()), "p5": float(q[0]), "p50": float(q[1]), "p95": float(q[2]), "max": float(x.max())}


# -- SVG -------------------------------------------------------------------------------------
INK = "#1d1d1f"
MUTED = "#6e6e73"
ACC = "#0a7d5a"
BAD = "#b3261e"
BAND = "#cfe8dc"


def svg_bins(tab, path, title):
    keys = list(tab)
    W, H = 900, 120 * ((len(keys) + 1) // 2) + 40
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" font-family="Helvetica, Arial, sans-serif" font-size="11">',
         f'<rect width="{W}" height="{H}" fill="#ffffff"/>', f'<text x="16" y="22" font-size="14" fill="{INK}">{title}</text>']
    for k, key in enumerate(keys):
        x0 = 16 + (k % 2) * 450
        y0 = 40 + (k // 2) * 120
        s.append(f'<text x="{x0}" y="{y0 + 12}" fill="{INK}">{key}</text>')
        rows = tab[key]
        bw = 400 / max(len(rows), 1)
        base = y0 + 100
        s.append(f'<line x1="{x0}" y1="{base - 76}" x2="{x0 + 400}" y2="{base - 76}" stroke="{BAD}" stroke-dasharray="3 3"/>')
        s.append(f'<text x="{x0 + 402}" y="{base - 73}" fill="{BAD}" font-size="9">95 %</text>')
        for i, r in enumerate(rows):
            if r["rate"] is None:
                continue
            h = 80 * r["rate"]
            s.append(f'<rect x="{x0 + i * bw + 2:.1f}" y="{base - h:.1f}" width="{bw - 4:.1f}" height="{h:.1f}" fill="{ACC}"/>')
            s.append(f'<text x="{x0 + i * bw + bw / 2:.1f}" y="{base - h - 3:.1f}" text-anchor="middle" fill="{INK}" font-size="9">{100 * r["rate"]:.0f}</text>')
            s.append(f'<text x="{x0 + i * bw + bw / 2:.1f}" y="{base + 11:.1f}" text-anchor="middle" fill="{MUTED}" font-size="9">{r["lo"]:g}-{r["hi"]:g}</text>')
    s.append("</svg>")
    open(path, "w").write("\n".join(s))


def svg_hist(series, path, title):
    """series: list of (label, values, (band_lo, band_hi) or None, unit, (lo, hi))"""
    W, H = 900, 150 * len(series) + 40
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" font-family="Helvetica, Arial, sans-serif" font-size="11">',
         f'<rect width="{W}" height="{H}" fill="#ffffff"/>', f'<text x="16" y="22" font-size="14" fill="{INK}">{title}</text>']
    for k, item in enumerate(series):
        label, vals, band, unit, (lo, hi) = item[:5]
        blabel = item[5] if len(item) > 5 else "human"
        y0 = 40 + k * 150
        vals = np.array([v for v in vals if v is not None], float)
        s.append(f'<text x="16" y="{y0 + 12}" fill="{INK}">{label} ({unit}), n = {len(vals)}</text>')
        x0, w, base = 60, 780, y0 + 120
        if band is not None:
            bx0 = x0 + w * (band[0] - lo) / (hi - lo)
            bx1 = x0 + w * (band[1] - lo) / (hi - lo)
            s.append(f'<rect x="{bx0:.1f}" y="{y0 + 20}" width="{bx1 - bx0:.1f}" height="100" fill="{BAND}"/>')
            s.append(f'<text x="{bx1 + 4:.1f}" y="{y0 + 30}" fill="{ACC}" font-size="9">{blabel}</text>')
        if len(vals):
            hist, e = np.histogram(np.clip(vals, lo, hi), bins=40, range=(lo, hi))
            hm = max(hist.max(), 1)
            for i, c in enumerate(hist):
                h = 95 * c / hm
                s.append(f'<rect x="{x0 + w * i / 40 + 1:.1f}" y="{base - h:.1f}" width="{w / 40 - 2:.1f}" height="{h:.1f}" fill="{INK}" fill-opacity="0.75"/>')
            med = float(np.median(vals))
            mx = x0 + w * (min(max(med, lo), hi) - lo) / (hi - lo)
            s.append(f'<line x1="{mx:.1f}" y1="{y0 + 20}" x2="{mx:.1f}" y2="{base}" stroke="{BAD}"/>')
            s.append(f'<text x="{mx + 3:.1f}" y="{y0 + 44}" fill="{BAD}" font-size="9">median {med:.2f}</text>')
        s.append(f'<line x1="{x0}" y1="{base}" x2="{x0 + w}" y2="{base}" stroke="{MUTED}"/>')
        for t in np.linspace(lo, hi, 6):
            tx = x0 + w * (t - lo) / (hi - lo)
            s.append(f'<text x="{tx:.1f}" y="{base + 13}" text-anchor="middle" fill="{MUTED}" font-size="9">{t:g}</text>')
    s.append("</svg>")
    open(path, "w").write("\n".join(s))


def main():
    name = sys.argv[1]
    rows = load(name)
    meta = json.load(open(os.path.join(RUNS, "eval", name, "meta.json")))
    out_dir = os.path.join(DOCS, "r5")
    os.makedirs(out_dir, exist_ok=True)
    n = len(rows)
    succ = [r for r in rows if r["success"]]
    causes = {}
    for r in rows:
        if not r["success"]:
            causes[str(r["cause"])] = causes.get(str(r["cause"]), 0) + 1
    # Failure list: every failure with its cause and throw (compact).
    fails = [{"seed": r["seed"], "cause": r["cause"], "held_s": r["held_s"], "D_mm": round(r["throw"]["D"] * 1000, 1),
              "mass_g": round(r["throw"]["mass"] * 1000, 1), "speed": r["throw"]["speed"], "spin_rps": r["throw"]["spin_rps"],
              "e": r["throw"]["e_ball"], "mu": r["throw"]["mu"], "lat_ms": round(r["throw"]["latency"] * 1000, 1),
              "pen_ratio": r["pen_ratio"]} for r in rows if not r["success"]]
    sel = succ if succ else rows
    rep = {
        "name": name, "meta": meta, "throws": n, "successes": len(succ), "rate": len(succ) / max(n, 1),
        "rate_ci95": 1.96 * np.sqrt(max(len(succ) / max(n, 1) * (1 - len(succ) / max(n, 1)), 0) / max(n, 1)),
        "pass_100k": len(succ) >= 100_000, "pass_95pct": len(succ) / max(n, 1) >= 0.95,
        "causes": causes, "bins": bin_table(rows),
        "contact_truth_successes": {
            "pen_max_mm": stats([r["pen_max_mm"] for r in succ]), "pen_over_allowance_ratio": stats([r["pen_ratio"] for r in succ]),
            "pen_excess_mm_all": stats([r["pen_excess_mm"] for r in rows]), "floating_ticks_all": stats([r["floating"] for r in rows]),
            "throws_with_penetration_over_allowance": int(sum(1 for r in rows if (r["pen_excess_mm"] or 0) > 0)),
            "throws_with_floating_contact": int(sum(1 for r in rows if (r["floating"] or 0) > 0)),
        },
        "timing_successes": {
            "closure_onset_before_contact_ms": stats([r["lead_ms"] for r in sel]),
            "aperture_peak_over_D": stats([r["ap_max"] for r in sel]),
            "aperture_at_closure_over_D": stats([r["ap_at_fire"] for r in sel]),
            "aperture_peak_before_contact_ms": stats([r["ap_max_before_ms"] for r in sel]),
            "wrist_give_mm": stats([r["give_mm"] for r in sel]),
            "peak_contact_force_n": stats([r["peak_force_n"] for r in sel]),
        },
        "human": {k: HUMAN[k]["value"] for k in HUMAN},
        "failures": fails[:5000],
        "failures_total": len(fails),
    }
    if any(r.get("fw_faults") is not None for r in rows):
        rep["fw_faults"] = stats([r.get("fw_faults") or 0 for r in rows])
    json.dump(rep, open(os.path.join(out_dir, f"eval_{name}.json"), "w"), indent=1)
    svg_bins(rep["bins"], os.path.join(out_dir, f"eval_{name}_bins.svg"), f"Catch rate per condition (%), {name}, {n} held-out throws")
    svg_hist([
        ("closure onset before contact", [r["lead_ms"] for r in sel], tuple(HUMAN["closure_onset_before_contact_ms"]["value"]), "ms", (-20, 120)),
        ("peak grip aperture / ball diameter", [r["ap_max"] for r in sel], tuple(HUMAN["grip_aperture_ratio"]["value"]), "ratio", (0.5, 3.0)),
        ("peak aperture before contact", [r["ap_max_before_ms"] for r in sel], tuple(HUMAN["max_aperture_before_contact_ms"]["value"]), "ms", (0, 400)),
        ("wrist give along the ball path", [r["give_mm"] for r in sel], (20, 60), "mm", (-10, 80)),
    ], os.path.join(out_dir, f"eval_{name}_timing.svg"), f"Catch timing against human data ({'successes' if succ else 'all throws'}), {name}")
    svg_hist([
        ("max penetration / pad allowance", [r["pen_ratio"] for r in rows], (0, 1.0), "ratio", (0, 2.0), "allowed"),
        ("max penetration", [r["pen_max_mm"] for r in rows], None, "mm", (0, 6)),
    ], os.path.join(out_dir, f"eval_{name}_contact.svg"), f"Contact truth, {name}: penetration against the pad compression (band = allowed)")
    print(json.dumps({k: rep[k] for k in ("throws", "successes", "rate", "causes")}))


if __name__ == "__main__":
    main()
