# HandKit bill of materials

## Revision R5 (current, 2026-11-27)

Produced by `python3 handkit/pcb/tools/bom_r5.py` (rebuilds `bom.json` and `bom.csv` from the
R3 list kept in `bom-r3.json`, dropping the servo and carrier lines) and
`python3 handkit/pcb/tools/actuator.py` (writes `handkit/actuator.json`). Actuator choice and
its numbers: `actuator-choice.md`. Elbow cap and power: `docs/handkit/pcb/power.md`.

Totals (one hand, 12 muscle units since the second motorised thumb axis TAB was added on
2026-11-27): **55 lines, 1,285.27 USD**, of which 214.08 USD verified on the vendor page (the
12 motors). The HK-MD stack + HK-ENC parts are 6.51 USD per set at LCSC prices read on
2026-11-27 (every code checked on its page), 16.12 USD per set with an estimated 125 USD of
JLCPCB fees over 13 sets (12 plus one spare). With 11 units the total was 1,259.45 USD.

### What changed after the second review (2026-11-27)

| Finding | Change in the BOM |
|---|---|
| 2 Drivers back in the product | stacks, bank, chopper, fuses and hub in the elbow cap: 12-way fuse block replaced by PCB fuse clips (`fuse_clips`); new `xt60`, `wire_10` (10 AWG pair, 1.5 m to the supply box), `gland` (M20); phase leads at most 0.25 m and encoder ribbons at most 0.3 m (notes of `wire_18`, `ribbon_enc`); relay and ideal diode stay in the supply box |
| 9 Local VM decoupling | new `vm_polymer`: one 220 uF 16 V polymer per stack at HK-MD-P J1/J2 (DigiKey search, not read) |
| 10 NTC not on LCSC | C95939 ("Part not found" on lcsc.com) replaced by **C525371** (RESI TCTR0402F10K0F3950T, 10k B3950 0402, page live), second source **C49247682** (R+O HNTC0402-103F3950FB); price and stock did not show in the page text, so the line is marked not verified |

### What changed after the first review (2026-11-27)

| Finding | Change in the BOM |
|---|---|
| 3 Wrong LCSC codes | Every code re-read on its LCSC page. Wrong ones fixed: NTC C25768 (a 22k resistor) to **C95939** (Sunlord 10k B3950 0402); R27 C4184 (0603) to **C25765** (20k 0402). The published files with C2894658, C2681427, C2867264, C8678 are regenerated from the source (C3036056, C5127773, C2058943, C113958). Crystal changed to the 10 pF load part **C50430** (15 pF caps give about 10.5 pF). THVD1450DRBR (stock 0) replaced by **THVD1450DGKR C2860896** (VSSOP-8, new footprint); MT6701CT-STD (stock 0) by **MT6701CT-STD-R C3003196** (stock 182) |
| 1, 2 Regeneration and supply | LRS-350-12 (29 A) replaced by **RSP-750-12** (62.5 A); new lines: bus bank 6 x 3300 uF 25 V, ideal diode (LM74700 + 40 V FET), brake chopper (comparator, FET, 1 ohm 50 W resistor) |
| 8 Fusing | single 30 A fuse dropped; 12-way fuse block and one 10 A ATO fuse per unit (C142683) |
| 4 Fit | driver stack moves off the unit (then to a driver bay, since the second review to the elbow cap); magnet 6 x 1.5 mm |
| 14 E-stop text, shops | the `estop` line now says one thing (NC 1 in the relay coil, NC 2 to the hub input); the fruugo.ca heat shrink and RobotShop 22 AWG lines point to Amazon searches |

### LCSC codes, verified 2026-11-27

| Part | LCSC | Price (50 to 100) | JLC stock |
|---|---|---|---|
| RP2354A | C41378174 | 1.20 | 6,214 |
| DRV8300DPWR | C3036056 | 0.38 to 0.44 | 5.8k |
| DMN3008SFG-7 (x6) | C384563 | 0.246 | 24.4k |
| MT6701CT-STD-R (HK-ENC) | C3003196 | 1.02 to 1.27 | 182 |
| INA181A1IDBVR (x2) | C2058943 | 0.32 to 0.37 | 951 |
| THVD1450DGKR | C2860896 | 0.60 | 5,493 |
| ME6211C33M5G-N | C82942 | 0.043 | 202k |
| SMAJ15A | C113958 | 0.0426 | 93.8k |
| 2 mOhm 1 W 1206 shunt (x2) | C5127773 | 0.088 | 15.0k |
| 12 MHz 3225 crystal, CL 10 pF | C50430 | 0.083 | 8.4k |
| 3.3 uH 2016 inductor | C42411119 (alt C41405891) | 0.25 | 4,808 |
| NTC 10k B3950 0402 | C525371 (second source C49247682) | not shown (0.0124 used) | not shown |
| 100 nF 0402 16 V / 50 V | C1525 / C307331 | 0.003 / 0.008 | millions |
| 1 uF 0402, 15 pF 0402, 4.7 uF 0603 | C52923, C1548, C19666 | under 0.02 | millions |
| 10 uF 0805 25 V, 10 uF 1206 50 V | C15850, C13585 | 0.031, 0.091 | millions |
| 0402 resistors 10k, 100k, 20k, 1k, 120R | C25744, C25741, C25765, C11702, C25079 | about 0.001 | millions |

### Not verified (R5)

- Every DigiKey, Amazon and Micro Center price (the readers were refused; numbers from search
  snippets, marked `low`).
- The motor in a SPEC shop: none found, exception asked (`actuator-choice.md`).
- The NTC C525371 price and stock (the page text showed neither).
- JLCPCB fees (not quoted), the shunt's short-time overload rating (not on the LCSC page; 34 A
  gives 2.3 W in a 1 W part for up to 1.6 s).

---

## R3 (superseded)

## SPEC changes

### Revision R3 (lead ruling 2026-11-26, SPEC section 4S), BOM and electronics consequences

1. **Sheath: 4 mm lined bicycle shift housing** (Jagwire LEX-SL class, 10 m roll), 22 sheaths of
   about 0.35 m, with 4 mm ferrules at both ends. Chosen over close-wound 2.0 / 3.2 mm steel
   spring because no spring source sold by the metre was found and the shift housing comes
   lined and compressionless. The liner bore is not measured; the 0.5 mm line must run free in
   it. PTFE 1 x 2 mm now serves only as short guides inside the hand.
2. **Mechanical additions:** 693ZZ bearings (10-pack, 6 used: wrist gimbal 4, thumb CMC 2),
   bronze flanged sleeves 3 x 5 x 4 mm (20-pack), M5 hollow barrel adjusters (3 x 10-pack, one per
   tendon), 3 mm stainless pins for terminations and idlers (50-pack), M2 ball links (20) and
   M2 pushrods (10) for the five palm abduction drives, thin CA glue.
3. **Palm SC09 on the thumb bus:** one 900 mm cable from the new board connector J18 through the
   wrist bore, the five SC09 chained in the palm. No palm hub board. Servo cables: 9 runs (2
   Waveshare 6-packs). 30 AWG silicone stranded wire for FSR leads across the finger joints.
4. **Fans:** two 40 mm 5 V 4-pin PWM fans (Noctua NF-A4x10 5V PWM class) on J26 and J27, PWM on
   GP13 at 25 kHz, tach on GP14 and GP16. Fan header pack added to the board parts.
5. **Temperature read:** no hardware; register 63 on both servo types, read with the feedback.


### Revision R2 (lead ruling 2026-11-26, SPEC section 4R), electronics consequences

1. **Servos: 13 STS3215 7.4 V version (B0G2576KKN) + 5 SC09 (B0C3QGLGB8).** SC09 on ids 1, 4, 7,
   10, 14 (abductions); STS3215 on the 11 flexors and the wrist.
2. **Tendon: braided UHMWPE about 0.5 mm, 100 lb** (KastKing SuperPower 100 lb chosen; ASIN not
   read). Brands differ at 100 lb (0.50 to 0.56 mm): check it runs freely in the 1 mm PTFE bore.
3. **Supply: one 6 V 20 A 120 W supply on one rail**, not two 10 A supplies on split rails (a
   second input, split servo rails and two current senses for no gain).
4. **Rocker and e-stop NC #1 move to the supply's AC input** (in series in the live wire). No
   switch on the 6 V side: no affordable DC switch or e-stop contact is rated for 16 to 20 A.
   The firmware still stops on NC #2 (GP6) within 4 ms.
5. **Fuse: 20 A ATC blade fuse in an inline 12 AWG holder at the supply** (replaces the 10 A
   5 x 20 mm fuse on the board).
6. **Wire 12 AWG and an XT60 plug** (30 A, keyed) for the supply leads; J1 becomes two 12 AWG
   solder holes (replaces the 5.08 mm screw terminals, rated about 15 A).
7. **Reverse polarity FET: SQP120P06-07L** (60 V, 8.8 mOhm at -4.5 V) with a clip heatsink,
   bought from DigiKey (not on Amazon). The IRF4905 would lose 9 W at 16 A.
8. **Shunt: two 5 mOhm in parallel, current sense 0.1 V/A** (33 A full scale). The firmware
   constant `isense_ma` (0.2 V/A) must change to 0.1 V/A.
9. **PCB in 2 oz copper** (order option); the power strips are sized for 16 A in 2 oz only.
10. **Bus series resistors 100 ohm** (were 220) for 12 servo loads on the fingers bus.
11. Firmware cap 16 A covers everything up to a full squeeze at the 110 N tendon cap (17 A) less
    6 %; the 20 A supply covers that case with the wrist stalled (19.2 A).

### First pass (R1), still valid

- SC09 voltage range 4.0 to 7.4 V (Feetech sheet; Waveshare's 4.8 to 8.4 V is wrong), 13.2 g.
- STS3215: buy the 7.4 V version; the 12 V version gives about half its torque at 6 V.
- Three buses: fingers UART0 GP0/GP1/GP2, thumb UART1 GP8/GP9 dir GP7, wrist PIO GP10/GP11/GP12
  (the firmware now drives all three; pin map checked against `handkit/fw-pico/src/board.rs`).
- Thumb chain split 2 + 2 over J14 and J15.
- 74HC126 at 3.3 V; MCP6002 x40 current amplifier (INA180 not on Amazon); Pico 2 with headers on
  two 1 x 20 sockets; supply sense 22k / 10k on ADC1 GP27.
- Dowel pins are 304 stainless, not hardened. SC09 potentiometer is a wear item (abductions
  only in R2). FSR 400 kept.

## Totals

| | USD |
|---|---|
| **Total, one hand, buying every listing once (kits and multipacks whole)** | **906.43** |
| Servos (13 x STS3215 + 5 x SC09) | 265.82 |
| Actuation (servos, tendon line, PTFE guides, shift housing, ferrules, barrel adjusters) | 359.82 |
| Board (PCB 2 oz order and every part pack, fan headers) | 149.80 |
| Mechanical (pins, screws, inserts, bearings, sleeves, ball links, pushrods, CA glue) | 100.00 |
| Power (supply, buck 6-pack, fuse holder, fuses, XT60, two fans) | 92.89 |
| Wiring | 75.00 |
| Sensors (5 x FSR 400) | 49.95 |
| Print (PETG + TPU spools) | 43.98 |
| Controls (AC cord, rocker 10-pack, e-stop) | 29.00 |
| Controller (Pico 2) | 5.99 |

R2 total was 754.53 USD: R3 adds 151.90 USD (sheaths and tensioners 56, mechanical 50, fans
30, the rest wiring and the fan header pack). R1 total was 660.72 USD: R2 added 93.81 USD, of which 88.00 is servos (11 SC09 replaced by
STS3215) and 5.81 the net of the power path and tendon changes. The STS3215 price is the Waveshare store low end (16.99); at the Amazon
range of 20 to 28 the servos alone come to 305 to 409 USD.

Prices dated 2026-11-26, **unverified**: Amazon blocked page fetches, so most Amazon prices are
estimates from comparable listings (confidence "low"). Stock is unverified for every line. A
second hand costs about 380 USD (servos, FSRs, supply, Pico, PCB share and print).

Mass on the hand and forearm, estimate: **about 1,740 g** (R3 adds housing, fans, bearings
and fittings): servos 781 g (13 x 55 + 5 x 13.2),
PETG 541 g and TPU 45 g (solid masses from `docs/handkit/cad/assembly.json`, which is still the
R1 CAD; the R3 forearm and palm will differ), board 58 g, fasteners, sheaths and cables. Supply,
e-stop and mains parts are off the hand.

## Files

| File | What |
|---|---|
| `bom.json` | Every line: name, source, ASIN or Micro Center SKU, link, unit price per listing, pack size, quantity needed, packs, line cost, unit mass, mass on the hand, price date, confidence, board references, notes; plus totals |
| `bom.csv` | The same lines as CSV, with a TOTAL row |

## Rebuild

```
python3 -I handkit/pcb/tools/bom.py
```

The line data lives in `handkit/pcb/tools/bom.py`; edit a price there and rerun.

## What was checked

- ASINs and Micro Center product pages were found through search on 2026-11-26. Prices with
  confidence "medium" come from the maker's store or a retailer snippet; "low" are estimates.
- Servo voltage, torque, current and mass come from the Feetech datasheets (SCS0009, STS3215)
  and the Waveshare wiki; where they disagree, the Feetech sheet is used and the difference is
  noted.
- Board parts in `bom.json` match `docs/handkit/pcb/handkit-carrier-bom.csv` (64 parts, values
  checked line by line).

## Not checked

- No live Amazon price, no stock check, no order placed.
- No chosen ASIN (search links): shift housing, ferrules, barrel adjusters, bearings, sleeves,
  pins, ball links, pushrods, CA glue, fans, fan headers, 30 AWG wire, 6 V 20 A supply, tendon line, inline fuse holder, ATC fuses,
  XT60 pairs, 12 AWG wire, AC cord, MCP6002, Mini-SPOX 3-pin header, TO-220 heatsink, M3
  standoffs.
- Not on Amazon: SQP120P06-07L (DigiKey), PCB (JLCPCB), heat shrink and 22 AWG kit listings
  (Walmart, RobotShop). DigiKey MCP6002-E/P is the op-amp fallback (0.50 USD).
- Footprints are not measured on the bought parts.
- Print masses come from the R1 CAD.
