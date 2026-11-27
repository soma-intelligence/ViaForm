"""Builds docs/handkit/render/HandKit-assembly-guide.pdf (system Python 3 + reportlab).

python3 handkit/render/make_guide.py [OUT.pdf]

Sources, read fresh every run: docs/handkit/assembly/steps.md (text), docs/handkit/assembly/
images (step_NN_*.png, exploded_view.png, print_plates.png), docs/handkit/pcb/assembly.md and its
images, docs/handkit/render/handkit_hero.png for the cover. A small Markdown subset is converted:
headings, paragraphs, bullet and numbered lists, pipe tables, images, `code` and **bold**.
"""
import glob
import tempfile
import os
import re
import sys
import datetime

from reportlab.lib import colors
from reportlab.lib.enums import TA_LEFT
from reportlab.lib.pagesizes import A4
from reportlab.lib.styles import ParagraphStyle
from reportlab.lib.units import mm
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.platypus import (Image, KeepTogether, ListFlowable, ListItem, PageBreak, Paragraph,
                                SimpleDocTemplate, Spacer, Table, TableStyle)

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
D = os.path.join(REPO, "docs", "handkit")
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(D, "render", "HandKit-assembly-guide.pdf")

FONT, BOLD, MONO = "Helvetica", "Helvetica-Bold", "Courier"
for name, path in (("HK", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"),
                   ("HKB", "/System/Library/Fonts/Supplemental/Arial Bold.ttf")):
    if os.path.exists(path):
        pdfmetrics.registerFont(TTFont(name, path))
if "HK" in pdfmetrics.getRegisteredFontNames():
    FONT = "HK"
    BOLD = "HKB" if "HKB" in pdfmetrics.getRegisteredFontNames() else "HK"
    pdfmetrics.registerFontFamily("HK", normal="HK", bold=BOLD, italic="HK", boldItalic=BOLD)

INK = colors.HexColor("#16171a")
MUTED = colors.HexColor("#5d6068")
ACCENT = colors.HexColor("#1a5cf0")
RULE = colors.HexColor("#d9dbe0")

S = {
    "body": ParagraphStyle("body", fontName=FONT, fontSize=9.2, leading=12.6, textColor=INK, alignment=TA_LEFT),
    "small": ParagraphStyle("small", fontName=FONT, fontSize=7.8, leading=10, textColor=MUTED),
    "h1": ParagraphStyle("h1", fontName=BOLD, fontSize=20, leading=24, textColor=INK, spaceAfter=6),
    "h2": ParagraphStyle("h2", fontName=BOLD, fontSize=13.5, leading=17, textColor=INK, spaceBefore=6, spaceAfter=4),
    "h3": ParagraphStyle("h3", fontName=BOLD, fontSize=10.5, leading=14, textColor=INK, spaceBefore=4, spaceAfter=2),
    "cell": ParagraphStyle("cell", fontName=FONT, fontSize=7.6, leading=9.6, textColor=INK),
    "cellb": ParagraphStyle("cellb", fontName=BOLD, fontSize=7.6, leading=9.6, textColor=INK),
    "cover": ParagraphStyle("cover", fontName=BOLD, fontSize=34, leading=38, textColor=INK),
    "sub": ParagraphStyle("sub", fontName=FONT, fontSize=12, leading=16, textColor=MUTED),
}
W, H = A4
FRAME_W = W - 36 * mm


def inline(s):
    s = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    s = re.sub(r"\*\*(.+?)\*\*", r"<b>\1</b>", s)
    s = re.sub(r"`([^`]+)`", r'<font face="Courier">\1</font>', s)
    s = re.sub(r"\[([^\]]+)\]\(([^)]+)\)", r"\1", s)
    return s


_TMP = tempfile.mkdtemp(prefix="hk_guide_")


def _small(path, max_px=1600):
    """JPEG copy at most max_px wide (keeps the PDF small); the original if Pillow is missing."""
    try:
        from PIL import Image as PImage
    except ImportError:
        return path
    im = PImage.open(path).convert("RGB")
    if im.width > max_px:
        im = im.resize((max_px, round(im.height * max_px / im.width)), PImage.LANCZOS)
    out = os.path.join(_TMP, f"{len(os.listdir(_TMP)):03d}.jpg")
    im.save(out, quality=88)
    return out


def image(path, max_w=FRAME_W, max_h=120 * mm):
    if not os.path.exists(path):
        return Paragraph(inline(f"(image missing: {os.path.relpath(path, REPO)})"), S["small"])
    path = _small(path)
    from reportlab.lib.utils import ImageReader
    iw, ih = ImageReader(path).getSize()
    k = min(max_w / iw, max_h / ih)
    return Image(path, width=iw * k, height=ih * k)


def table(rows):
    data = [[Paragraph(inline(c), S["cellb"] if r == 0 else S["cell"]) for c in row] for r, row in enumerate(rows)]
    n = max(len(r) for r in rows)
    data = [r + [""] * (n - len(r)) for r in data]
    # Column widths proportional to text length, clamped.
    lens = [max(len(rows[r][c]) if c < len(rows[r]) else 0 for r in range(len(rows))) for c in range(n)]
    lens = [min(max(l, 6), 70) for l in lens]
    tot = sum(lens)
    cw = [FRAME_W * l / tot for l in lens]
    t = Table(data, colWidths=cw, repeatRows=1)
    t.setStyle(TableStyle([
        ("LINEBELOW", (0, 0), (-1, 0), 0.8, INK),
        ("LINEBELOW", (0, 1), (-1, -1), 0.3, RULE),
        ("VALIGN", (0, 0), (-1, -1), "TOP"),
        ("LEFTPADDING", (0, 0), (-1, -1), 3),
        ("RIGHTPADDING", (0, 0), (-1, -1), 3),
        ("TOPPADDING", (0, 0), (-1, -1), 2.5),
        ("BOTTOMPADDING", (0, 0), (-1, -1), 2.5),
    ]))
    return t


def md_flow(text, base_dir, skip_h1=False, image_h=110 * mm):
    """Markdown subset to flowables."""
    out = []
    lines = text.splitlines()
    i = 0
    para = []

    def flush():
        if para:
            out.append(Paragraph(inline(" ".join(x.strip() for x in para)), S["body"]))
            out.append(Spacer(1, 4))
            para.clear()

    while i < len(lines):
        ln = lines[i]
        st = ln.strip()
        if not st:
            flush()
            i += 1
            continue
        m = re.match(r"^(#{1,4})\s+(.*)", st)
        if m:
            flush()
            lvl = len(m.group(1))
            if not (skip_h1 and lvl == 1):
                out.append(Paragraph(inline(m.group(2)), S["h1" if lvl == 1 else "h2" if lvl == 2 else "h3"]))
            i += 1
            continue
        m = re.match(r"^!\[([^\]]*)\]\(([^)]+)\)", st)
        if m:
            flush()
            out.append(image(os.path.join(base_dir, m.group(2)), max_h=image_h))
            if m.group(1):
                out.append(Paragraph(inline(m.group(1)), S["small"]))
            out.append(Spacer(1, 6))
            i += 1
            continue
        if st.startswith("|"):
            flush()
            rows = []
            while i < len(lines) and lines[i].strip().startswith("|"):
                cells = [c.strip() for c in lines[i].strip().strip("|").split("|")]
                if not all(re.match(r"^:?-{2,}:?$", c) for c in cells if c):
                    rows.append(cells)
                i += 1
            out.append(table(rows))
            out.append(Spacer(1, 6))
            continue
        m = re.match(r"^(\s*)([-*]|\d+\.)\s+(.*)", ln)
        if m:
            flush()
            items = []
            numbered = m.group(2)[0].isdigit()
            while i < len(lines):
                mm_ = re.match(r"^(\s*)([-*]|\d+\.)\s+(.*)", lines[i])
                if mm_:
                    items.append(mm_.group(3))
                    i += 1
                elif lines[i].startswith("  ") and lines[i].strip() and items:
                    items[-1] += " " + lines[i].strip()
                    i += 1
                else:
                    break
            lf = ListFlowable([ListItem(Paragraph(inline(x), S["body"]), leftIndent=12) for x in items],
                              bulletType="1" if numbered else "bullet", start="1" if numbered else None,
                              bulletFontName=FONT, bulletFontSize=8.5, leftIndent=12)
            out.append(lf)
            out.append(Spacer(1, 4))
            continue
        para.append(ln)
        i += 1
    flush()
    return out


def split_steps(md):
    """steps.md -> (preamble, [(n, title, body)])."""
    parts = re.split(r"^## (\d+)\. (.*)$", md, flags=re.M)
    pre = parts[0]
    steps = []
    for k in range(1, len(parts), 3):
        steps.append((int(parts[k]), parts[k + 1].strip(), parts[k + 2]))
    return pre, steps


def on_page(canvas, doc):
    canvas.saveState()
    canvas.setFont(FONT, 7.5)
    canvas.setFillColor(MUTED)
    canvas.drawString(18 * mm, 10 * mm, "HandKit assembly guide")
    canvas.drawRightString(W - 18 * mm, 10 * mm, str(doc.page))
    canvas.setStrokeColor(RULE)
    canvas.setLineWidth(0.4)
    canvas.line(18 * mm, 13.5 * mm, W - 18 * mm, 13.5 * mm)
    canvas.restoreState()


def on_cover(canvas, doc):
    pass


def main():
    img_dir = os.path.join(D, "assembly", "images")
    steps_md = open(os.path.join(D, "assembly", "steps.md")).read()
    pre, steps = split_steps(steps_md)
    story = []
    # Cover.
    story.append(Spacer(1, 18 * mm))
    story.append(Paragraph("HandKit", S["cover"]))
    story.append(Spacer(1, 4))
    story.append(Paragraph("Assembly guide: printed hand, tendons, servos and carrier board", S["sub"]))
    story.append(Spacer(1, 10 * mm))
    hero = os.path.join(D, "render", "handkit_hero.png")
    story.append(image(hero, max_h=105 * mm))
    story.append(Spacer(1, 8 * mm))
    story.append(Paragraph(inline(
        "A five-finger, human-size robotic hand you print at home on a 256 x 256 mm bed, designed with "
        "ViaForm. 18 bus servos, 22 joints, PETG structure with Voronoi dorsal shells and TPU 95A pads."),
        S["body"]))
    story.append(Spacer(1, 4))
    story.append(Paragraph(inline(
        f"Built {datetime.date.today().isoformat()} from docs/handkit/assembly/steps.md, "
        "docs/handkit/pcb/assembly.md and the renders in docs/handkit/assembly/images. "
        "Hand frame: +Z distal, +Y dorsal, +X radial (thumb side), right hand."), S["small"]))
    story.append(PageBreak())
    # Overview: exploded view, plates, hardware.
    story.append(Paragraph("The kit", S["h1"]))
    story.append(image(os.path.join(img_dir, "exploded_view.png"), max_h=115 * mm))
    story.append(Paragraph("Exploded view of every part: dark PETG shells, grey cores, warm grey TPU pads, "
                           "steel pins, servos and the carrier board.", S["small"]))
    story.append(Spacer(1, 6))
    story.append(image(os.path.join(img_dir, "print_plates.png"), max_h=95 * mm))
    story.append(Paragraph("Print plates, from docs/handkit/cad/plates (PETG dark, TPU 95A warm grey).",
                           S["small"]))
    story.append(PageBreak())
    story += md_flow(pre, os.path.join(D, "assembly"), skip_h1=True)
    story.append(PageBreak())
    # Steps.
    story.append(Paragraph("Hand and forearm assembly", S["h1"]))
    story.append(Paragraph("Each figure shows the step's parts in colour (blue shells, orange cores and "
                           "mechanism parts, green pads, purple servos, steel pins) at their exploded "
                           "positions; arrows point to where each part seats. The rest of the hand is ghosted.",
                           S["small"]))
    story.append(Spacer(1, 6))
    for n, title, body in steps:
        imgs = sorted(glob.glob(os.path.join(img_dir, f"step_{n:02d}_*.png")))
        block = [Paragraph(inline(f"{n}. {title}"), S["h2"])]
        if imgs:
            block.append(image(imgs[0], max_h=100 * mm))
            block.append(Spacer(1, 4))
        story.append(KeepTogether(block))
        story += md_flow(body, os.path.join(D, "assembly"))
        story.append(Spacer(1, 8))
    story.append(PageBreak())
    # PCB.
    pcb_md = open(os.path.join(D, "pcb", "assembly.md")).read()
    story.append(Paragraph("Carrier board", S["h1"]))
    story += md_flow(pcb_md, os.path.join(D, "pcb"), skip_h1=True, image_h=85 * mm)
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    doc = SimpleDocTemplate(OUT, pagesize=A4, leftMargin=18 * mm, rightMargin=18 * mm, topMargin=16 * mm,
                            bottomMargin=18 * mm, title="HandKit assembly guide", author="HandKit (ViaForm)")
    doc.build(story, onFirstPage=on_cover, onLaterPages=on_page)
    print("wrote", OUT)


if __name__ == "__main__":
    main()
