#!/usr/bin/env python3
"""HandKit BOM for SPEC revision R5 (electronics workstream).

Builds docs/handkit/bom/bom.json and bom.csv from the R3 list (kept as bom-r3.json, written
once on the first run) by dropping the R3 servo and carrier-board lines and adding the R5
muscle units, HK-MD drivers, hub and supply. Prices marked confidence "verified" were read on
the vendor page on the date given; everything else is an estimate. Run from anywhere:
    python3 handkit/pcb/tools/bom_r5.py
"""
import csv
import json
import os
import shutil

ROOT = os.path.normpath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
BOM = os.path.join(ROOT, "docs", "handkit", "bom")
DATE = "2026-11-27"
# Muscle units per hand: 12 since 2026-11-27 (TAB, the second motorised thumb axis).
N_UNITS = 12

# R3 lines that R5 removes (servos, their cables, the carrier board and its parts, FSRs with
# no input left on the hub, the 6 V supply).
DROP = {
    "sc09": "R5: no SC09 (abductions are passive in R5 unless the CAD says otherwise)",
    "st3215": "R5: replaced by the 12 muscle units",
    "servo_cables": "R5: no servo bus",
    "spox_header": "R5: no servo bus",
    "spox_kit": "R5: no servo bus",
    "pcb": "R5: the R3 carrier board is replaced by the HK-MD drivers and the hub",
    "hc126": "R3 carrier part", "cd4051": "R3 carrier part", "mcp6002": "R3 carrier part",
    "pfet": "R3 carrier part", "heatsink": "R3 carrier part", "shunt": "R3 carrier part",
    "schottky": "R3 carrier part", "leds": "R3 carrier part", "fan_header": "R3 carrier part",
    "fsr400": "R5 hub has no FSR inputs; contact comes from the series-elastic estimate",
    "psu": "R5: 12 V 62.5 A supply instead",
    "fuse": "R5: replaced by fuse10 (one 10 A fuse per unit) and the fuse block",
}

# HK-MD parts per driver (both discs) plus HK-ENC, LCSC unit price at 50 to 100 read on
# 2026-11-27 (LCSC product pages and JLCPCB parts search; second pass after the review found
# five wrong codes), C-number, verified flag. Every code below was checked against its page.
MD_PARTS = [
    ("RP2354A", "C41378174", 1, 1.20, True),
    ("DRV8300DPWR", "C3036056", 1, 0.441, True),
    ("DMN3008SFG-7", "C384563", 6, 0.246, True),
    ("MT6701CT-STD-R (HK-ENC; JLC stock 182)", "C3003196", 1, 1.27, True),
    ("INA181A1IDBVR", "C2058943", 2, 0.365, True),
    ("THVD1450DGKR VSSOP-8 (replaces DRBR, stock 0)", "C2860896", 1, 0.60, True),
    ("ME6211C33M5G-N", "C82942", 1, 0.043, True),
    ("SMAJ15A", "C113958", 1, 0.0426, True),
    ("2 mOhm 1206 1 W shunt HoLR1206D", "C5127773", 2, 0.088, True),
    ("12 MHz 3225 crystal CL 10 pF X322512MMB4SI", "C50430", 1, 0.083, True),
    ("3.3 uH 2016 inductor AOTA-B201610S3R3 (JLC stock 4808)", "C42411119", 1, 0.25, True),
    ("NTC 10k B3950 0402 RESI TCTR0402F10K0F3950T (second source C49247682)", "C525371", 1, 0.0124, False),
    ("100 nF 0402 16 V (C1525) x 11, 100 nF 50 V (C307331) x 3, 1 uF 0402 (C52923) x 2, 15 pF (C1548) x 2, 4.7 uF 0603 (C19666) x 2, 10 uF 0805 (C15850) x 1, 10 uF 1206 50 V (C13585) x 2", "basic", 23, 0.0075, True),
    ("0402 resistors: 10k (C25744) x 5, 100k (C25741), 20k (C25765), 1k (C11702), 120R (C25079)", "basic", 9, 0.0011, True),
]
# JLCPCB order of 13 sets (12 + 1 spare), not quoted: three 30 mm 2-layer boards x 13
# (HK-MD-L two-sided assembly, HK-MD-P and HK-ENC one side), setup and extended-part fees.
JLC_ORDER_FEES_USD = 125.0
MD_SETS = N_UNITS + 1


def md_unit_cost():
    parts = sum(q * p for _, _, q, p, _ in MD_PARTS)
    return parts, parts + JLC_ORDER_FEES_USD / MD_SETS


def item(id, group, name, source, url, unit, pack, qty, mass, conf, note, refs=""):
    packs = qty if pack == 1 else -(-qty // pack)
    return {
        "id": id, "group": group, "name": name, "source": source, "asin": "", "mc_sku": "", "url": url,
        "unit_price_usd": round(unit, 2), "pack_size": pack, "qty_needed": qty, "packs": packs,
        "line_usd": round(unit * packs, 2), "unit_mass_g": mass, "mass_on_hand_g": round((mass or 0) * qty, 1),
        "price_date": DATE, "confidence": conf, "board_refs": refs, "note": note,
    }


def main():
    r3 = os.path.join(BOM, "bom-r3.json")
    if not os.path.exists(r3):
        shutil.copy(os.path.join(BOM, "bom.json"), r3)
    base = json.load(open(r3))
    items = [i for i in base["items"] if i["id"] not in DROP]
    for i in items:
        if i["id"] == "term_pins":
            # R5 adds 7 ring pins and 6 output pins of 3 mm per cycloid (13 per unit).
            i["qty_needed"] = 44 + 13 * N_UNITS
            i["packs"] = -(-i["qty_needed"] // i["pack_size"])
            i["line_usd"] = round(i["unit_price_usd"] * i["packs"], 2)
            i["note"] += " R5: plus %d for the %d cycloid stages (7 ring + 6 output pins each); length per the CAD." % (13 * N_UNITS, N_UNITS)
        if i["id"] == "fans":
            i["note"] = "R5: forearm motor bay, mandatory (6 units holding at 12 A put 32 W in the forearm: +54 K without fans, +6 K with two). 5 V from the hub, always on."
        if i["id"] == "estop":
            i["note"] = "R5: one NC contact in series with the 12 V relay coil (the button cuts 12 V even if the hub hangs), the other NC contact to the hub's e-stop input (GP6), which drops RUN to every driver. Off the hand."
        if i["id"] == "wire_12":
            i["note"] = "R5: inside the supply box only (PSU to ideal diode to relay to the XT60), 2 x 0.2 m."
        if i["id"] == "wire_22":
            i["source"] = "Amazon search (not read)"
            i["url"] = "https://www.amazon.com/s?k=22+AWG+silicone+wire+kit"
            i["confidence"] = "low"
            i["note"] = "E-stop and hub signal leads."
        if i["id"] == "heat_shrink":
            i["source"] = "Amazon search (not read)"
            i["url"] = "https://www.amazon.com/s?k=heat+shrink+tubing+assortment+560"
            i["confidence"] = "low"
            i["note"] = "Assortment for the lead and ribbon joints."
        if i["id"] == "fans":
            i["note"] = "R5: forearm and elbow cap, mandatory: six units holding at 12 A put about 20 W of motor copper and about 12 W of driver loss (FETs, shunts, logic) in the arm. 5 V from the hub, always on."
    parts, per_md = md_unit_cost()
    items += [
        item("motor_2207", "actuation", "iFlight XING2 2207 1855KV FPV motor (12N14P, 50 mOhm, 31.6 g)", "iFlight store (US shipping); GetFPV, RaceDayQuads",
             "https://shop.iflight.com/xing2-2207-4s-6s-fpv-motor-unibell-pro1464", 17.84, 1, N_UNITS, 31.6, "verified",
             "Price read on the vendor page 2026-11-27 with 1855KV selected. Amazon listing not read (Amazon blocks automated readers). US retailer prices not read (403/429); search snippets say 21 to 29 USD."),
        item("magnet", "actuation", "Diametric NdFeB magnet 6 x 1.5 mm for the MT6701 (pack of 20)", "Amazon search (not read)",
             "https://www.amazon.com/s?k=diametrically+magnetized+magnet+6x1.5mm", 12.0, 20, N_UNITS, 0.3, "low",
             "Glued on the bottom end of each motor shaft, 0.75 mm in the circlip recess, 1.25 mm above the encoder."),
        item("brg_6700", "actuation", "6700ZZ bearing 10 x 15 x 4 mm (10 pcs)", "Amazon search (not read)",
             "https://www.amazon.com/s?k=6700ZZ+bearing+10+pcs", 9.0, 10, 2 * N_UNITS, 2.0, "low", "Cycloid cam, 2 per unit (actuator.json stage)."),
        item("brg_6802", "actuation", "6802ZZ bearing 15 x 24 x 5 mm (10 pcs)", "Amazon search (not read)",
             "https://www.amazon.com/s?k=6802ZZ+bearing+10+pcs", 12.0, 10, N_UNITS, 7.0, "low", "Cycloid output, 1 per unit."),
        item("hk_md", "board", "HK-MD muscle driver, assembled pair of 30 mm discs (HK-MD-L + HK-MD-P), JLCPCB order of 13 sets",
             "JLCPCB PCBA (parts LCSC)", "https://jlcpcb.com/", per_md, 1, N_UNITS, 6.0, "medium",
             "Parts %.2f USD per set (HK-MD-L, HK-MD-P, HK-ENC) at LCSC prices read 2026-11-27, every code checked on its page; plus %.0f USD of PCB, assembly setup and extended-part fees per order of %d sets spread over %d (fees not quoted). Gerbers, BOM and CPL: docs/handkit/pcb/md/{logic,power,enc}. The stacks sit in the elbow cap (4 layers of 3, docs/handkit/pcb/cap-envelope.md); HK-ENC on the motor base." % (parts, JLC_ORDER_FEES_USD, MD_SETS, MD_SETS), "HK-MD-L, HK-MD-P, HK-ENC"),
        item("b2b", "board", "1.27 mm 1 x 13 male header + female socket strips (sets of 10)", "Amazon search (not read)",
             "https://www.amazon.com/s?k=1.27mm+pin+header+female+socket", 9.0, 10, N_UNITS, 0.5, "low", "Board-to-board J8, hand-soldered after assembly.", "J8"),
        item("psu12", "power", "Mean Well RSP-750-12, 12 V 62.5 A enclosed supply", "DigiKey 1866-4290-ND",
             "https://www.digikey.com/en/products/result?keywords=RSP-750-12", 199.0, 1, 1, 1600.0, "low",
             "In the supply box off the hand, behind the ideal diode; one 10 AWG pair to the elbow cap. Five units closing together peak at 61 A in the SIL (hub budget 55 A, under-voltage foldback from 10 V, 19.8 mF in the cap). Price from search snippets (186 to 211 USD), DigiKey refused the reader."),
        item("bus_caps", "power", "3300 uF 25 V low-ESR radial electrolytic (Panasonic FC/FR class)", "DigiKey search (not read)",
             "https://www.digikey.com/en/products/result?keywords=EEU-FC1E332", 2.5, 1, 6, 12.0, "low",
             "Local bank in the elbow cap next to the drivers, 6 in parallel = 19.8 mF (16 x 25 mm each, one 25 mm layer of the cap): covers ms peaks above the supply and absorbs regeneration (docs/handkit/pcb/power.md)."),
        item("ideal_diode", "power", "TI LM74700QDBVRQ1 ideal-diode controller + Infineon BSC010N04LS6 40 V 1 mOhm N-MOSFET", "LCSC C2941042 + DigiKey (not read)",
             "https://www.lcsc.com/product-detail/C2941042.html", 3.3, 1, 1, 1.0, "low",
             "Supply to bus: regeneration cannot reach the PSU output (its OVP trips at 13.8 to 15.4 V). Prices from search snippets."),
        item("chopper", "power", "Brake chopper: TLV7011DBVR comparator (C702117), logic-level 40 V N-MOSFET, 1 ohm 50 W aluminium resistor (Ohmite HS50-1R-J)", "DigiKey (not read)",
             "https://www.digikey.com/en/products/result?keywords=HS50-1R-J", 10.5, 1, 1, 35.0, "low",
             "In the elbow cap on the bank. On at 15.0 V, off at 14.5 V: it switches in the SIL now (1.1 to 2.2 J per close-open cycle of five units: the short leads burn less in copper). Prices from search snippets."),
        item("fuse_clips", "power", "PCB-mount ATO fuse clips (Keystone 3557-2 class), pairs", "Amazon search (not read)",
             "https://www.amazon.com/s?k=ATO+fuse+holder+PCB+mount", 12.0, 20, N_UNITS, 2.0, "low",
             "A fuse strip on the cap's bus board: one fused 12 V feed per HK-MD stack; the bus board's ground plane is the star point."),
        item("xt60", "power", "XT60 connector pair (genuine Amass), 60 A", "Amazon search (not read)",
             "https://www.amazon.com/s?k=Amass+XT60+connector", 9.0, 5, 1, 4.0, "low",
             "12 V into the elbow cap through the gland; the only power line leaving the elbow."),
        item("wire_10", "wiring", "10 AWG silicone wire, red and black, 3 m each", "Amazon search (not read)",
             "https://www.amazon.com/s?k=10+AWG+silicone+wire+red+black", 22.0, 1, 1, 160.0, "low",
             "Supply box to elbow cap, 1.5 m pair (10 mOhm loop): 55 A budget with a 0.55 V drop."),
        item("gland", "mechanical", "M20 x 1.5 nylon cable gland, 6 to 12 mm clamp", "Amazon search (not read)",
             "https://www.amazon.com/s?k=M20+cable+gland+nylon", 7.0, 10, 1, 5.0, "low",
             "The single elbow gland: 10 AWG pair, USB-C cable, e-stop pair (about 10 mm bundle)."),
        item("vm_polymer", "power", "220 uF 16 V polymer aluminium capacitor, 8 x 8 mm SMD (Panasonic OS-CON / Nichicon class)", "DigiKey search (not read)",
             "https://www.digikey.com/en/products/result?keywords=220uF+16V+polymer", 0.6, 1, N_UNITS, 1.0, "low",
             "One per stack, soldered across HK-MD-P J1/J2 (review 2 finding 9): damps the lead-pair ring."),
        item("fuse10", "power", "10 A ATO blade fuse Littelfuse 0287010.PXCN", "LCSC C142683",
             "https://www.lcsc.com/product-detail/C142683.html", 0.0619, 1, N_UNITS + 2, 1.0, "medium",
             "One per unit (12) plus 2 spares; 18 AWG leads carry 13 A peaks."),
        item("wire_18", "wiring", "18 AWG silicone wire, 3 colours, 10 m each", "Amazon search (not read)",
             "https://www.amazon.com/s?k=18+AWG+silicone+wire+3+colors", 18.0, 1, 1, 60.0, "low",
             "Motor phase leads, 3 x at most 0.25 m per unit (6 mOhm with the crimp), and the 12 V pair from the fuse strip to each stack."),
        item("ribbon_enc", "wiring", "28 AWG 1.27 mm flat ribbon, 10 conductors, 5 m (split to 6-way)", "Amazon search (not read)",
             "https://www.amazon.com/s?k=1.27mm+flat+ribbon+cable+28AWG", 9.0, 1, 1, 30.0, "low",
             "Encoder cables, 6-way, at most 0.3 m from each HK-ENC (J10) to its HK-MD-L (J9), soldered both ends, routed apart from the phase leads."),
        item("rs485_hub", "controller", "THVD1450 or MAX3485 class RS-485 transceiver module, 3.3 V (pack)", "Amazon search (not read)",
             "https://www.amazon.com/s?k=MAX3485+module+3.3V", 8.0, 5, 1, 2.0, "low", "Hub side of the bus; must do 6 Mbit/s (MAX3485 10 Mbit/s).", "HUB"),
        item("vm_relay", "power", "12 V 40 A automotive relay with socket (SPST NO)", "Amazon search (not read)",
             "https://www.amazon.com/s?k=12V+40A+relay+socket", 9.0, 1, 1, 30.0, "low",
             "In the supply box. 12 V switch: coil driven by the hub (GP7 through a logic MOSFET, over the gland) in series with the e-stop NC contact, so the button cuts 12 V even if the hub hangs. 40 A contacts carry the 55 A budget only for short peaks: use a 70 A relay if the measured average exceeds 35 A.", "HUB"),
        item("ribbon", "wiring", "28 AWG 6-wire flat ribbon, 3 m, plus 1.27 mm IDC-free solder ends", "Amazon search (not read)",
             "https://www.amazon.com/s?k=28AWG+6+wire+ribbon+cable", 8.0, 1, 1, 10.0, "low", "Driver bus daisy chain (5V, GND, A, B, RUN, GND), inside the elbow cap only (signal ground; power returns go to the star point)."),
        item("perfboard", "controller", "Perfboard 50 x 70 mm (pack) for the hub", "Amazon search (not read)",
             "https://www.amazon.com/s?k=perfboard+50x70", 7.0, 10, 1, 8.0, "low", "Hub in the elbow cap: Pico 2, RS-485 module, buck, connectors (not laid out in ViaForm).", "HUB"),
    ]
    total = round(sum(i["line_usd"] for i in items), 2)
    groups = {}
    for i in items:
        groups[i["group"]] = round(groups.get(i["group"], 0) + i["line_usd"], 2)
    out = {
        "name": "HandKit bill of materials (one hand, SPEC revision R5)",
        "date": DATE,
        "currency": "USD",
        "price_status": "Verified on the vendor page on 2026-11-27: the motor (iFlight store) and every LCSC part of HK-MD and HK-ENC (codes re-checked after the review). Everything else is an estimate (Amazon, Micro Center and DigiKey refused automated readers). Check every link before buying.",
        "rule": base["rule"],
        "total_usd": total,
        "total_by_group_usd": groups,
        "verified_usd": round(sum(i["line_usd"] for i in items if i["confidence"] == "verified"), 2),
        "md_parts_per_set_usd": round(parts, 2),
        "md_parts": [{"part": n, "lcsc": c, "qty": q, "unit_usd": p, "verified": v} for n, c, q, p, v in MD_PARTS],
        "dropped_from_r3": DROP,
        "mass_on_hand_g_estimate": round(sum(i["mass_on_hand_g"] or 0 for i in items), 1),
        "items": items,
    }
    json.dump(out, open(os.path.join(BOM, "bom.json"), "w"), indent=2)
    with open(os.path.join(BOM, "bom.csv"), "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(items[0].keys()))
        w.writeheader()
        for i in items:
            w.writerow(i)
    print(f"R5 BOM: {len(items)} lines, total {total} USD, verified {out['verified_usd']} USD, HK-MD parts {parts:.2f} USD/set, {per_md:.2f} with fees")


if __name__ == "__main__":
    main()
