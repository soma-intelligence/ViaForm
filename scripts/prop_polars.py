#!/usr/bin/env python3
"""Generate NeuralFoil polars for the prop5 propeller module.

Run with the venv outside the repo:
    ~/.cache/viaform/prop-venv/bin/python scripts/prop_polars.py

Output: docs/generative/prop5/polars.json and docs/generative/prop5/airfoils/<name>.dat

Displacement thickness: NeuralFoil returns boundary-layer momentum thickness theta and shape
factor H at 32 stations along each surface (index 0 = leading edge side, index 31 = trailing
edge), both divided by chord. delta* = theta * H at the last station (index 31). Arrays are
indexed [re][alpha].
"""
import json
import warnings
from pathlib import Path

import aerosandbox as asb
import numpy as np

# (output name, aerosandbox database name)
AIRFOILS = [
    ("e387", "e387"),
    ("sd7037", "sd7037"),
    ("s1223", "s1223"),
    ("clarky", "clarky"),
    ("sd8000", "sd8000"),
    ("goe417a", "goe417a"),
    ("naca4412", "naca4412"),
]
NCRIT = 7.0
RE = np.geomspace(1e4, 3e5, 12)
ALPHA = np.arange(-10.0, 20.0 + 0.25, 0.5)
OUT = Path(__file__).resolve().parent.parent / "docs" / "generative" / "prop5"


def sig5(a):
    a = np.asarray(a, dtype=float)
    out = np.zeros_like(a)
    nz = a != 0
    mag = np.floor(np.log10(np.abs(a[nz])))
    scale = 10.0 ** (4 - mag)
    out[nz] = np.round(a[nz] * scale) / scale
    return out


def rounded(m):
    return [[float(x) for x in sig5(row)] for row in m]


def main():
    (OUT / "airfoils").mkdir(parents=True, exist_ok=True)
    airfoils = []
    for name, db in AIRFOILS:
        af = asb.Airfoil(db)
        xy = af.coordinates
        np.savetxt(OUT / "airfoils" / f"{name}.dat", xy, fmt="%.6f", header=name, comments="")
        # thickness / chord: max vertical gap between upper and lower at common x
        xs = np.linspace(0, 1, 401)
        up = af.upper_coordinates()
        lo = af.lower_coordinates()
        tc = float(np.max(np.interp(xs, up[::-1, 0], up[::-1, 1]) - np.interp(xs, lo[:, 0], lo[:, 1])))
        cl, cd, cm, dt, db_, xt, conf = [], [], [], [], [], [], []
        for re in RE:
            with warnings.catch_warnings():
                warnings.simplefilter("ignore")
                r = af.get_aero_from_neuralfoil(alpha=ALPHA, Re=float(re), n_crit=NCRIT, model_size="xlarge")
            cl.append(r["CL"]); cd.append(r["CD"]); cm.append(r["CM"])
            dt.append(r["upper_bl_theta_31"] * r["upper_bl_H_31"])
            db_.append(r["lower_bl_theta_31"] * r["lower_bl_H_31"])
            xt.append(r["Top_Xtr"]); conf.append(r["analysis_confidence"])
        entry = {"name": name, "tc": round(tc, 5), "cl": rounded(cl), "cd": rounded(cd), "cm": rounded(cm),
                 "dstar_top": rounded(dt), "dstar_bot": rounded(db_), "xtr_top": rounded(xt),
                 "confidence": rounded(conf)}
        for k, v in entry.items():
            if k not in ("name", "tc"):
                assert np.all(np.isfinite(np.array(v))), f"NaN in {name}.{k}"
        airfoils.append(entry)
        print(name, "tc", entry["tc"], "ok")
    data = {"source": f"NeuralFoil xlarge via AeroSandbox {asb.__version__}, UIUC coordinates",
            "ncrit": 7, "re": [float(f"{x:.5g}") for x in RE], "alpha_deg": [float(a) for a in ALPHA],
            "airfoils": airfoils}
    (OUT / "polars.json").write_text(json.dumps(data, separators=(",", ":")))


if __name__ == "__main__":
    main()
