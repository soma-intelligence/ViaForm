"""Independent check of the HandKit Gerbers: parse every file with gerbonara and render the
main layers with pygerber (both public Python Gerber libraries).

    python3 -m venv /tmp/gv && /tmp/gv/bin/pip install pygerber gerbonara
    /tmp/gv/bin/python -I handkit/pcb/tools/gerber_view.py docs/handkit/pcb/gerbers docs/handkit/pcb/render
"""
import os
import sys
import warnings

from gerbonara import ExcellonFile, GerberFile
from pygerber.gerberx3.api.v2 import ColorScheme
from pygerber.gerberx3.api.v2 import GerberFile as PGFile

src, out = sys.argv[1], sys.argv[2]
for f in sorted(os.listdir(src)):
    p = os.path.join(src, f)
    with warnings.catch_warnings(record=True) as w:
        warnings.simplefilter("always")
        x = ExcellonFile.open(p) if f.endswith(".drl") else GerberFile.open(p)
        bb = x.bounding_box() if len(x.objects) else None
        print(f"gerbonara {f}: objects={len(x.objects)} bbox={bb} warnings={[str(i.message).split(': ')[-1] for i in w]}")
for f, cs, name in [
    ("HandKit_Carrier.GTL", ColorScheme.COPPER, "gerber-top-copper.png"),
    ("HandKit_Carrier.GBL", ColorScheme.COPPER, "gerber-bottom-copper.png"),
    ("HandKit_Carrier.GTO", ColorScheme.SILK, "gerber-top-silk.png"),
    ("HandKit_Carrier.GTS", ColorScheme.SOLDER_MASK, "gerber-top-mask.png"),
]:
    PGFile.from_file(os.path.join(src, f)).parse().render_raster(os.path.join(out, name), dpmm=12, color_scheme=cs)
    print("pygerber rendered", f, "->", name)
