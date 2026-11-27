"""Slice every HandKit plate with the Bambu Studio CLI and record print time and grams.

Usage: python3 handkit/cad/scripts/slice.py [docs/handkit/cad]

Bambu Lab A1, 0.4 nozzle, 0.20 mm Standard. PETG plates: Bambu PETG Basic, 3 walls, 15 %
gyroid, tree supports (the parts are oriented so supports land only on hidden faces). TPU
plates: Bambu TPU 95A, 3 walls, 20 % gyroid, tree supports. The system presets are
flattened first (the CLI does not resolve "inherits" on its own).
"""
import glob
import json
import os
import re
import subprocess
import sys
import zipfile

APP = "/Applications/BambuStudio.app/Contents/MacOS/BambuStudio"
SYS = os.path.expanduser("~/Library/Application Support/BambuStudio/system/BBL")


def index(kind):
    out = {}
    for f in glob.glob(f"{SYS}/{kind}/*.json"):
        try:
            d = json.load(open(f))
        except Exception:
            continue
        if "name" in d:
            out[d["name"]] = d
    return out


def flat(name, idx):
    d = idx[name]
    base = flat(d["inherits"], idx) if d.get("inherits") else {}
    base.update({k: v for k, v in d.items() if k != "inherits"})
    return base


def make(kind, name, overrides, path):
    d = flat(name, index(kind))
    d.update(overrides)
    d["from"] = "system"
    json.dump(d, open(path, "w"), indent=1)


support_mm3 = {}


def parse(gcode_3mf):
    """Time (s) and grams from the sliced project's slice_info.config."""
    with zipfile.ZipFile(gcode_3mf) as z:
        info = z.read("Metadata/slice_info.config").decode()
        gcode = [n for n in z.namelist() if n.endswith(".gcode")]
        supports = 0
        if gcode:
            text = z.read(gcode[0]).decode(errors="ignore")
            supports = len(re.findall(r"; FEATURE: Support", text))
            # Support filament: E moved inside Support features (relative E), as mm3 of 1.75 mm
            # filament.
            in_sup = False
            e_sup = 0.0
            for line in text.splitlines():
                if line.startswith("; FEATURE:"):
                    in_sup = "Support" in line
                elif in_sup and line.startswith("G1") and " E" in line:
                    m = re.search(r" E(-?[0-9.]+)", line)
                    if m and float(m.group(1)) > 0:
                        e_sup += float(m.group(1))
            support_mm3[gcode_3mf] = round(e_sup * 3.14159265 * 0.875 ** 2, 1)
    pred = re.search(r'key="prediction" value="([0-9.]+)"', info)
    weight = re.search(r'key="weight" value="([0-9.]+)"', info)
    return (float(pred.group(1)) if pred else None, float(weight.group(1)) if weight else None, supports)


def main():
    out = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "docs/handkit/cad")
    plates = sorted(glob.glob(f"{out}/plates/plate_*.3mf"))
    plates = [p for p in plates if not p.endswith(".gcode.3mf")]
    pres = f"{out}/plates/presets"
    os.makedirs(pres, exist_ok=True)
    make("machine", "Bambu Lab A1 0.4 nozzle", {}, f"{pres}/machine.json")
    common = {
        "wall_loops": "3",
        "sparse_infill_pattern": "gyroid",
        "enable_support": "1",
        "support_type": "tree(auto)",
        "support_threshold_angle": "40",
        # A fixed 3 mm outer brim: the auto brim grew past the 8 mm part gap and Bambu
        # stopped on "gcode path conflicts" between neighbours.
        "brim_type": "outer_only",
        "brim_width": "3",
        "curr_bed_type": "Textured PEI Plate",
    }
    make("process", "0.20mm Standard @BBL A1", dict(common, name="HandKit 0.20 PETG", sparse_infill_density="15%"), f"{pres}/process_petg.json")
    make("process", "0.20mm Standard @BBL A1", dict(common, name="HandKit 0.20 TPU", sparse_infill_density="20%"), f"{pres}/process_tpu.json")
    make("filament", "Bambu PETG Basic @BBL A1", {}, f"{pres}/filament_petg.json")
    make("filament", "Bambu TPU 95A @BBL A1", {}, f"{pres}/filament_tpu.json")
    rows = []
    for p in plates:
        fam = "tpu" if "_tpu_" in os.path.basename(p) else "petg"
        dst = p.replace(".3mf", ".gcode.3mf")
        cmd = [
            APP, "--orient", "0", "--arrange", "0",
            "--load-settings", f"{pres}/machine.json;{pres}/process_{fam}.json",
            "--load-filaments", f"{pres}/filament_{fam}.json",
            "--slice", "0", "--export-3mf", dst, p,
        ]
        # The CLI writes result.json into its working directory: keep it inside the outputs.
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=3600, cwd=os.path.join(out, "plates"))
        row = {"plate": os.path.relpath(p, out), "material": fam.upper(), "returncode": r.returncode}
        if r.returncode == 0 and os.path.exists(dst):
            t, g, sup = parse(dst)
            row.update({"sliced": os.path.relpath(dst, out), "time_s": t, "time_h": round(t / 3600, 2) if t else None, "grams": g, "support_features": sup, "support_mm3": support_mm3.get(dst)})
        else:
            row["log_tail"] = (r.stdout + r.stderr)[-600:]
        print(row, flush=True)
        rows.append(row)
    ok = [r for r in rows if r.get("grams")]
    summary = {
        "printer": "Bambu Lab A1, 0.4 mm nozzle, 0.20 mm Standard, textured PEI",
        "petg": "Bambu PETG Basic, 3 walls, 15 % gyroid, tree supports (40 deg)",
        "tpu": "Bambu TPU 95A, 3 walls, 20 % gyroid, tree supports (40 deg)",
        "plates": rows,
        "total_hours": round(sum(r["time_s"] for r in ok) / 3600, 2),
        "total_grams": round(sum(r["grams"] for r in ok), 1),
        "petg_grams": round(sum(r["grams"] for r in ok if r["material"] == "PETG"), 1),
        "tpu_grams": round(sum(r["grams"] for r in ok if r["material"] == "TPU"), 1),
        "support_mm3_total": round(sum(r.get("support_mm3") or 0 for r in ok), 1),
    }
    json.dump(summary, open(f"{out}/slice.json", "w"), indent=1)
    print(json.dumps({k: v for k, v in summary.items() if k != "plates"}, indent=1))


if __name__ == "__main__":
    main()
