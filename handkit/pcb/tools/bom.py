"""HandKit bill of materials: writes docs/handkit/bom/bom.json and bom.csv.

Run from the repo root:
    python3 -I handkit/pcb/tools/bom.py

Prices were gathered on 2026-11-26 from search snippets and store pages. Amazon blocked direct
page fetches, so most Amazon prices are estimates (confidence "low"). Every price and every
stock state is unverified: check each link before buying.
"""
import csv
import json
import math
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
OUT = os.path.join(ROOT, "docs", "handkit", "bom")
DATE = "2026-11-26"

A = "https://www.amazon.com/dp/"

# Fields: id, group, name, source, asin, mc_sku, url, unit price (per pack), pack size,
# quantity needed for one hand, unit mass g (per piece, None = not on the hand),
# confidence, board refs, note.
ROWS = [
    # Actuation
    ("sc09", "actuation", "Waveshare SC09 serial bus servo (Feetech SCS0009 class), 2.3 kg.cm at 6 V", "Amazon", "B0C3QGLGB8", None, A + "B0C3QGLGB8", 8.99, 1, 5, 13.2, "medium", "", "SPEC R3: abductions only (ids 1, 4, 7, 10, 14), mounted in the palm, on the thumb bus through J18. Range 4.0 to 7.4 V (Feetech sheet). Mass 13.2 g on the Feetech sheet, 21 g on the Waveshare page. Price is the Waveshare store price. Each servo ships with one 5264 lead and a small pass-through board."),
    ("st3215", "actuation", "Waveshare ST3215 serial bus servo, 7.4 V version (19.5 kg.cm at 7.4 V, about 15 at 6 V)", "Amazon", "B0G2576KKN", None, A + "B0G2576KKN", 16.99, 1, 13, 55.0, "medium", "", "SPEC R2: 11 flexors + 2 wrist. Buy the 7.4 V version, not the 12 V one. Price is the Waveshare store low end; Amazon US expected 20 to 28 each (13 x 24 = 312 USD at the middle of that range)."),
    ("tendon", "actuation", "KastKing SuperPower braided UHMWPE line, 100 lb, about 0.5 mm, 327 yd", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=KastKing+SuperPower+braided+100lb", 16.00, 1, 1, 4.0, "low", "", "SPEC R2 tendon: 0.5 mm, 100 lb (445 N). Diameter per size differs by brand (0.50 to 0.56 mm at 100 lb); check it passes the 1 mm PTFE bore. About 25 m used."),
    ("ptfe", "actuation", "uxcell PTFE tube 1 mm ID x 2 mm OD, 5 m", "Amazon", "B012T95N6K", None, A + "B012T95N6K", 11.00, 1, 1, 23.5, "low", "", "R3: short routing guides inside the hand only (bare PTFE never takes the sheath reaction, rule C5). On-hand mass about 10 g."),
    ("housing", "actuation", "4 mm lined bicycle shift housing, 10 m roll (Jagwire LEX-SL class)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=jagwire+4mm+shift+housing+10m", 30.00, 1, 1, 60.0, "low", "", "R3 sheath (rule C5 option 2): 22 sheaths of about 0.35 m = 7.7 m. Compressionless, lined; the 0.5 mm line runs in the liner. Liner bore not measured. Alternative: PTFE 1 x 2 mm inside a close-wound 2.0 / 3.2 mm steel spring (no Amazon listing found that is sold by the metre). On-hand mass about 8 g/m."),
    ("ferrules", "actuation", "4 mm shift housing end caps / ferrules (pack)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=4mm+shift+housing+end+caps", 7.00, 50, 44, 0.3, "low", "", "Both ends of 22 sheaths, seated in the forearm and palm stop plates."),
    ("barrel_adj", "actuation", "M5 hollow bicycle barrel adjuster (10 pcs)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=M5+barrel+adjuster+bike+10+pcs", 10.00, 10, 22, 1.0, "low", "", "R3 tensioner (rule C13): one per tendon at the forearm stop, bore about 1.5 mm, takes the 4 mm housing."),
    ("dowels", "mechanical", "304 stainless dowel pin assortment, 220 pcs, M2 to M5 (includes 3 mm)", "Amazon", "B0BB6N4B5Y", None, A + "B0BB6N4B5Y", 15.00, 1, 1, 18.0, "low", "", "Not hardened (SPEC asked for hardened). 304 is fine for PETG bushings at these loads; check pin length per joint against the CAD list. The CAD (R1 pass) uses 18 pins of 3 mm, 10 to 30 mm long: check the kit has 3 x 24 and 3 x 30 mm."),
    ("screws_inserts", "mechanical", "M2/M3/M4 socket cap screw kit 1290 pcs + 520 heat-set inserts", "Amazon", "B0GY8PC5G4", None, A + "B0GY8PC5G4", 35.00, 1, 1, 40.0, "low", "", "On-hand mass is an estimate until the CAD fastener list exists."),
    ("bearings", "mechanical", "693ZZ ball bearing 3 x 8 x 4 mm (10 pcs)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=693ZZ+bearing+10+pcs", 9.00, 10, 6, 1.0, "low", "", "R3 wrist gimbal (4) and thumb CMC (2); count to confirm against the CAD."),
    ("sleeves", "mechanical", "Oil-impregnated bronze flanged sleeve 3 x 5 x 4 mm (20 pcs)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=3x5x4mm+bronze+bushing+flanged", 9.00, 20, 16, 0.4, "low", "", "R3 joints (rule C12): MCP pairs and PIP; pressed into a 4.9 mm hole."),
    ("term_pins", "mechanical", "3 x 10 mm 304 stainless dowel pins (50 pcs)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=3mm+x+10mm+dowel+pin+50", 7.00, 50, 44, 0.6, "low", "", "R3 tendon terminations (rule C3, 3 turns round a 3 mm steel pin) and steel idlers (rule C6); about 2 per tendon."),
    ("ball_links", "mechanical", "M2 ball link / ball end set with M2 studs (20 pcs)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=M2+ball+link+set+RC", 9.00, 20, 10, 0.5, "low", "", "R3 palm abduction drive: 5 pushrods, two ball links each, SC09 horn to MCP yoke."),
    ("pushrods", "mechanical", "M2 threaded pushrod / turnbuckle rods, 50 mm (10 pcs)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=M2+threaded+pushrod+50mm+RC", 8.00, 10, 5, 1.2, "low", "", "Cut to length; left/right thread turnbuckles allow fine length adjust."),
    ("ca_glue", "mechanical", "Thin cyanoacrylate (CA) glue, 20 g", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=thin+CA+glue+20g", 8.00, 1, 1, None, "low", "", "R3: wicked into the tendon knots in their pockets (rule C3)."),
    ("petg", "print", "Inland PETG 1.75 mm 1 kg, black, cardboard spool", "Micro Center", None, "715482", "https://www.microcenter.com/product/503745/inland-175mm-petg-3d-printer-filament-1kg-carboard-spool-(22-lbs)-black", 18.99, 1, 1, 541.0, "medium", "", "Structure and shells. On-hand mass 541 g is the solid mass of every PETG part in docs/handkit/cad/assembly.json (sliced parts weigh less); one 1 kg spool covers it."),
    ("tpu", "print", "Inland TPU 1.75 mm 1 kg, grey (95A)", "Micro Center", None, None, "https://www.microcenter.com/product/610046/inland-175mm-gray-tpu-3d-printer-filament-1kg-spool-(22-lbs)", 24.99, 1, 1, 45.0, "medium", "", "Fingertip pads and skins, 45 g solid per docs/handkit/cad/assembly.json. Micro Center product id 610046 (SKU not shown in snippets)."),
    # Sensors
    ("fsr400", "sensors", "FSR 400 short tail force sensitive resistor", "Amazon", "B0CRKZ4SJS", None, A + "B0CRKZ4SJS", 9.99, 1, 5, 0.5, "low", "J20-J24", "Kept (SPEC section 4 option). Genuine Interlink part via Pololu 2727 at 13.49 if the Amazon one is a clone."),
    # Controller and power
    ("pico2", "controller", "Raspberry Pi Pico 2 with headers (RP2350)", "Micro Center", None, None, "https://www.microcenter.com/search/search_results.aspx?Ntt=raspberry+pi+pico+2+with+header", 5.99, 1, 1, 4.0, "medium", "U1", "With headers, so nothing to solder on the Pico. Micro Center product 692333, in store only (SKU not captured); Pico 2 without header is SKU 733642 at 4.99; Amazon alternative B0DG4MNRGK (no header) about 9.99."),
    ("psu", "power", "6 V 20 A 120 W enclosed switching supply, 100-240 V AC, screw terminals", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=6V+20A+120W+switching+power+supply", 30.00, 1, 1, None, "low", "J1", "SPEC R2. Off the hand. One supply on one rail (not two 10 A supplies, which would need a second input and split servo rails). Pick one with an output adjust trimmer and over-current protection."),
    ("buck", "power", "MP1584EN mini buck module, 4.5-28 V in, 3 A, 6 pack", "Amazon", "B01MQGMOKI", None, A + "B01MQGMOKI", 9.99, 6, 1, 2.0, "low", "U5", "Set to 5.0 V before fitting. At a 6 V input it may drop out to about 5.0 V minus dropout; VSYS accepts 1.8 to 5.5 V, so this is fine."),
    ("fans", "power", "40 mm 5 V 4-pin PWM fan (Noctua NF-A4x10 5V PWM class)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=Noctua+NF-A4x10+5V+PWM", 14.95, 1, 2, 9.0, "low", "J26 J27", "R3 servo bay cooling (rule D3), 4-pin PWM so the Pico drives pin 4 directly. Any 40 to 50 mm 5 V 4-pin PWM fan fits the header; a 3-pin fan runs at full speed only."),
    ("fan_header", "board", "4-pin PC fan header, 2.54 mm, polarised (pack)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=4+pin+PC+fan+header+PCB+2.54mm", 7.00, 10, 2, 0.5, "low", "J26 J27", "Molex 47053 class."),
    ("pcb", "board", "HandKit carrier PCB, 2 layers, 90 x 60 mm, 1.6 mm, 2 oz copper, HASL (JLCPCB, 5 pcs)", "JLCPCB (not Amazon)", None, None, "https://jlcpcb.com/", 25.00, 5, 1, 14.0, "low", "", "Order with 2 oz outer copper (the power strips are sized for it). Upload docs/handkit/pcb/handkit-carrier-gerbers.zip. Price is a typical 2 oz 2-layer 5-board order plus economy shipping; not quoted."),
    ("hc126", "board", "74HC126 quad tri-state buffer DIP-14 (10 pcs)", "Amazon", "B08FRPXSC3", None, A + "B08FRPXSC3", 8.00, 10, 1, 1.0, "low", "U2", "HC at 3.3 V. The HCT part (B016T49EE8) was out of stock; HC at 3.3 V is the right family anyway because the Pico drives it at 3.3 V."),
    ("cd4051", "board", "CD4051BE 8-channel analog mux DIP-16 (10 pcs)", "Amazon", "B0DFVF4QLP", None, A + "B0DFVF4QLP", 7.00, 10, 1, 1.0, "low", "U3", ""),
    ("mcp6002", "board", "MCP6002 dual rail-to-rail op-amp DIP-8 (pack)", "Amazon search (no ASIN found); DigiKey MCP6002-E/P 0.50 each", None, None, "https://www.amazon.com/s?k=MCP6002+DIP-8", 8.00, 10, 1, 0.5, "low", "U4", "Replaces the INA180 (not sold on Amazon). Gain 40 on a 5 mOhm low-side shunt."),
    ("pfet", "board", "SQP120P06-07L P-MOSFET 60 V, 8.8 mOhm at -4.5 V, TO-220 (Vishay)", "DigiKey (not on Amazon)", None, None, "https://www.digikey.com/en/products/result?keywords=SQP120P06-07L", 2.80, 1, 1, 2.0, "low", "Q1", "Reverse polarity at 16 to 20 A. The IRF4905 (35 mOhm at -6 V) would lose 9 W at 16 A. Alternative SUP75P03-07 (30 V, 10 mOhm at -4.5 V)."),
    ("heatsink", "board", "TO-220 clip-on aluminium heatsink (pack)", "Amazon search (no ASIN chosen)", None, None, "https://www.amazon.com/s?k=TO-220+clip+heatsink", 7.00, 10, 1, 3.0, "low", "Q1", "Any clip-on fin type up to 21 mm tall above the board, about 15 to 20 K/W."),
    ("fuse_holder", "power", "Inline ATC/ATO blade fuse holder, 12 AWG leads", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=12+AWG+inline+ATC+fuse+holder", 8.00, 4, 1, None, "low", "", "On the + supply lead, close to the supply: it protects the wire as well as the board. Check the leads are really 12 AWG."),
    ("fuse", "power", "ATC/ATO blade fuse 20 A (pack)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=ATC+20A+blade+fuse", 6.00, 10, 1, None, "low", "", "Sized to the 16 A firmware cap: a blade fuse carries 110 % for 100 h, so 20 A never blows in normal use and clears a short."),
    ("xt60", "power", "XT60 male + female connector pairs (pack)", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=XT60+connector+pairs", 9.00, 10, 1, 4.0, "low", "J1", "Keyed 30 A connector on the 12 AWG leads between the supply and the board: it cannot be plugged in reversed."),
    ("spox_header", "board", "Mini-SPOX 2.50 mm 3-pin vertical PCB header (5267 / Molex 22-03-5035 class), pack", "Amazon search (no ASIN found)", None, None, "https://www.amazon.com/s?k=5267+2.5mm+3+pin+header", 7.00, 20, 8, 0.5, "low", "J10-J17", "Mates the 5264 housing on the servo leads."),
    ("jst_xh", "board", "JST XH 2.54 mm connector kit, 720 pcs", "Amazon", "B0DQ1LD915", None, A + "B0DQ1LD915", 12.00, 1, 1, 3.0, "low", "J20-J25", "Six 2-pin headers on the board plus housings and crimps for the FSR and e-stop leads."),
    ("pico_sockets", "board", "1 x 20 female header 2.54 mm (20 pcs)", "Amazon", "B0CFDV41T9", None, A + "B0CFDV41T9", 7.00, 20, 2, 1.5, "low", "U1", "Two single rows, not one 2 x 20."),
    ("cap_1000", "board", "1000 uF 16 V 105 C electrolytic, 10 mm, 5 mm pitch (25 pcs)", "Amazon", "B08MZ42BYC", None, A + "B08MZ42BYC", 9.00, 25, 2, 2.5, "low", "C1 C2", "Check the can is 10 mm diameter with 5 mm lead pitch."),
    ("cap_100n", "board", "100 nF 50 V ceramic, 5.08 mm (100 pcs)", "Amazon", "B0CJQX1VSD", None, A + "B0CJQX1VSD", 7.00, 100, 5, 0.2, "low", "C3-C7", ""),
    ("resistors", "board", "1/4 W 1 % metal film resistor kit, 50 values x 10 (500 pcs)", "Amazon", "B0D4QFB2WD", None, A + "B0D4QFB2WD", 8.00, 500, 23, 0.2, "low", "R2-R24", "Values used: 100 x3, 330, 1k x5, 2.2k, 10k x10, 22k x2, 39k. Check the kit lists 39k and 22k."),
    ("shunt", "board", "2512 5 mOhm 2 W 1 % chip resistor (50 pcs)", "Amazon", "B09P15R66K", None, A + "B09P15R66K", 8.00, 50, 2, 0.1, "low", "R1 R25", "Two in parallel (2.5 mOhm): 0.32 W each at 16 A. The only SMD parts; bottom side, large pads, hand solderable."),
    ("schottky", "board", "1N5819 Schottky 1 A 40 V DO-41 (100 pcs)", "Amazon", "B079KG1TN2", None, A + "B079KG1TN2", 6.00, 100, 1, 0.3, "low", "D1", ""),
    ("leds", "board", "3 mm LED assortment with resistors (1000 pcs)", "Amazon", "B07GBFJ823", None, A + "B07GBFJ823", 12.00, 1000, 2, 0.2, "low", "D2 D3", "Red power, green status."),
    ("standoffs", "board", "M3 nylon standoff and screw kit", "Amazon search (no ASIN found)", None, None, "https://www.amazon.com/s?k=M3+nylon+standoff+kit", 9.00, 180, 4, 0.5, "low", "", "Four M3 x 6 mm standoffs under the board (5 mm minimum below for lead ends)."),
    # Wiring and controls
    ("ac_cord", "controls", "3-wire AC power cord with bare or ring-terminal ends, 18 AWG", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=3+prong+power+cord+pigtail+18+AWG", 9.00, 1, 1, None, "low", "", "Mains to the supply AC terminals through the rocker and e-stop NC #1. Earth to the supply earth terminal. Mains wiring: inside a closed box, by someone who has done it before."),
    ("rocker", "controls", "KCD4 DPST rocker switch 16 A 250 V AC (10 pcs)", "Amazon", "B07WZL3T3Y", None, A + "B07WZL3T3Y", 10.00, 10, 1, None, "low", "", "Now in the supply AC input (inside the enclosure), where its AC rating applies; it no longer carries the 6 V current. Off the hand."),
    ("estop", "controls", "22 mm emergency stop button, 2 NC contacts", "Amazon", "B09T6MH44Y", None, A + "B09T6MH44Y", 10.00, 1, 1, None, "low", "J25", "NC #1 in series with the rocker in the supply AC live line (cuts all servo power); NC #2 to J25 (firmware stops in 4 ms). Off the hand."),
    ("servo_cables", "wiring", "Waveshare 5264 3-pin servo cable, 6 pcs (3 x 300 mm + 3 x 900 mm)", "Amazon", "B0GVDFXF7Q", None, A + "B0GVDFXF7Q", 6.00, 6, 9, 3.0, "low", "J10-J18", "One cable from each board connector to the first servo of its branch; a 900 mm one runs through the wrist bore to the palm SC09 chain (J18)."),
    ("spox_kit", "wiring", "Mini-SPOX 5264 connector kit with pre-crimped 22 AWG leads", "Amazon", "B0CL9KWHLG", None, A + "B0CL9KWHLG", 14.00, 1, 1, 10.0, "low", "", "Spare housings and leads to make Y leads where a pass-through board does not fit."),
    ("wire_12", "wiring", "12 AWG silicone wire, red + black, 10 ft each", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=12+AWG+silicone+wire+red+black+10+ft", 16.00, 1, 1, 30.0, "low", "J1", "Supply leads: 2 x 0.5 m from the supply to J1 drop 0.05 V at 16 A. Mass on hand counts the last 0.3 m."),
    ("wire_22", "wiring", "22 AWG silicone wire, 6 colours", "RobotShop listing (Amazon equivalent)", None, None, "https://www.robotshop.com/products/plusivo-22awg-stranded-silicone-wire-kit-6-colors-7m-each", 15.00, 1, 1, 5.0, "low", "J20-J25", "FSR and e-stop signal leads."),
    ("wire_30", "wiring", "30 AWG silicone stranded wire, several colours", "Amazon search (ASIN not read)", None, None, "https://www.amazon.com/s?k=30+AWG+silicone+wire+kit", 9.00, 1, 1, 3.0, "low", "J20-J24", "FSR leads where they cross the finger joints (rule D5): stranded silicone, never solid."),
    ("heat_shrink", "wiring", "Heat shrink tubing 2:1 assortment, 560 pcs", "Walmart (Amazon equivalent)", None, None, "https://www.fruugo.ca/560pcs-heat-shrink-tubing-kit-21-tubes-electrical-insulated-wire-wrap-set-5-colors-12-sizes/p-334128674", 9.00, 560, 1, 1.0, "low", "", "Walmart sells the same kit at 8.66."),
]

FIELDS = ["id", "group", "name", "source", "asin", "mc_sku", "url", "unit_price_usd", "pack_size", "qty_needed", "packs", "line_usd", "unit_mass_g", "mass_on_hand_g", "price_date", "confidence", "board_refs", "note"]


def rows():
    out = []
    for r in ROWS:
        (rid, group, name, source, asin, mc, url, price, pack, need, mass, conf, refs, note) = r
        # Price is per listing (one pack); per-piece rows (pack 1) are bought `need` times.
        packs = need if pack == 1 else math.ceil(need / pack)
        if rid in ("tendon", "housing", "ca_glue", "petg", "tpu", "dowels", "screws_inserts", "jst_xh", "spox_kit", "wire_12", "wire_22", "heat_shrink", "psu", "estop", "ac_cord"):
            packs = 1
        line = round(price * packs, 2)
        if mass is None:
            on_hand = 0.0
        elif rid in ("ptfe", "housing", "tendon", "dowels", "screws_inserts", "petg", "tpu", "jst_xh", "spox_kit", "wire_12", "wire_22", "heat_shrink", "pcb"):
            on_hand = {"ptfe": 10.0, "housing": 62.0}.get(rid, mass)
        else:
            on_hand = round(mass * need, 1)
        out.append({
            "id": rid, "group": group, "name": name, "source": source, "asin": asin, "mc_sku": mc, "url": url,
            "unit_price_usd": price, "pack_size": pack, "qty_needed": need, "packs": packs, "line_usd": line,
            "unit_mass_g": mass, "mass_on_hand_g": on_hand, "price_date": DATE, "confidence": conf,
            "board_refs": refs, "note": note,
        })
    return out


def main():
    items = rows()
    total = round(sum(i["line_usd"] for i in items), 2)
    groups = {}
    for i in items:
        groups[i["group"]] = round(groups.get(i["group"], 0.0) + i["line_usd"], 2)
    mass = round(sum(i["mass_on_hand_g"] for i in items), 1)
    servo_cost = round(sum(i["line_usd"] for i in items if i["id"] in ("sc09", "st3215")), 2)
    doc = {
        "name": "HandKit bill of materials (one hand, SPEC revision R3)",
        "date": DATE,
        "currency": "USD",
        "price_status": "Prices and stock unverified. Amazon blocked page fetches on 2026-11-26, so most Amazon prices are estimates from comparable listings (confidence low). Check every link before buying.",
        "rule": "line_usd = unit_price_usd (one listing) x packs; packs = qty_needed for single-piece listings, else enough packs to cover qty_needed. Kits and spools count once.",
        "total_usd": total,
        "total_by_group_usd": groups,
        "servos_usd": servo_cost,
        "mass_on_hand_g_estimate": mass,
        "mass_note": "Parts carried by the hand and forearm (servos, print, board, sensors, fasteners, cables). Excludes the supply, e-stop and supply leads. PETG 541 g and TPU 45 g are solid masses from docs/handkit/cad/assembly.json. STS3215 55 g x 13, SC09 13.2 g x 5 (Feetech sheet).",
        "items": items,
    }
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, "bom.json"), "w") as f:
        json.dump(doc, f, indent=2)
        f.write("\n")
    with open(os.path.join(OUT, "bom.csv"), "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=FIELDS)
        w.writeheader()
        for i in items:
            w.writerow({k: ("" if i[k] is None else i[k]) for k in FIELDS})
        w.writerow({"id": "TOTAL", "line_usd": total, "mass_on_hand_g": mass, "price_date": DATE, "note": "prices and stock unverified"})
    print(json.dumps({"total_usd": total, "by_group": groups, "servos_usd": servo_cost, "mass_on_hand_g": mass, "lines": len(items)}, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
