# HandKit boards

## R5 (current hardware): HK-MD driver stack and HK-ENC encoder board

Written 2026-11-27 by the electronics workstream, revised the same day after two independent
reviews (`docs/handkit/review/electronics.md`, `electronics-2.md`). Three round 30 mm boards,
2 layers (HK-MD-L and HK-MD-P 1.6 mm with 2 oz outer copper, HK-ENC 0.8 mm: order notes), made
with the ViaForm PCB engine from `handkit/pcb`
(`src/md.rs`, `src/md_parts.rs`, `src/md_export.rs`, `src/bin/md.rs`):

| Board | Where | What | Parts | Connections | Vias | ERC | DRC | Airwires |
|---|---|---|---|---|---|---|---|---|
| HK-MD-L (`md/logic`) | elbow cap | RP2354A, 12 MHz clock, ME6211 3.3 V, THVD1450 RS-485, bus rows J6/J7, encoder ribbon J9 | 32 | 72 | 69 | 0 | 0 | 0 |
| HK-MD-P (`md/power`) | elbow cap, under HK-MD-L | DRV8300 gate driver, 6 x DMN3008SFG, 2 shunts + INA181, NTC, SMAJ15A, VM caps, phase pads | 33 | 86 | 84 | 0 | 0 | 0 |
| HK-ENC (`md/enc`) | on the motor base, one per unit | MT6701 14-bit magnetic encoder, 100 nF, ribbon pads J10 | 3 | 8 | 4 | 0 | 0 | 0 |

The HK-MD stacks sit in the elbow cap, 4 layers of 3, one stack per unit for 12 units (second review: SPEC 4T wants the
controller in the forearm or elbow cap; power, fusing, grounding and the choice between the
two layouts the review offered: `power.md`; envelope for CAD: `cap-envelope.md` and
`handkit/actuator.json` `elbow_cap`). Per unit, three 18 AWG phase leads (at most 0.25 m) and one 6-way 1.27 mm
ribbon (at most 0.3 m; J9 to J10: 3V3, DO, GND, CLK, GND, CSN) run to the motor.

Option B is the alternative, not the design. It packs the 12 channels on two 64 x 44 mm boards in
the 20 mm cap (HK-CAP, `handkit/pcb/src/cap.rs`). It routes clean on six layers (ERC 0, DRC 0,
0 airwires, `cap/README.md`) and needs an aluminium plate between the two boards for its heat
(`cap/envelope.md`). Choosing it is an owner decision. Other notes:

- Cap losses and heat: `cap-thermal.md`.
- RS-485 slot jitter: `rs485-jitter.md`.

### Rebuild

```
cd Soma_Tools/ViaForm
CARGO_TARGET_DIR=$PWD/target/hk-elec cargo build -j 4 --release -p handkit-pcb --bin handkit-md
./target/hk-elec/release/handkit-md            # all three boards, about 20 s
./target/hk-elec/release/handkit-md logic      # or power, enc
python3 -I handkit/pcb/tools/actuator.py       # handkit/actuator.json
python3 -I handkit/pcb/tools/bom_r5.py         # docs/handkit/bom (R5 lines)
```

Each board folder holds the KiCad board, the ViaForm project, Gerbers (zip and unzipped,
Protel names), the JLCPCB BOM (LCSC column) and CPL, the grouped BOM, the netlist,
`board.json` (outline, holes, connectors, heights for CAD) and `checks.json` (ERC, DRC,
airwires, Gerber structure check).

### Review fixes on the boards (2026-11-27)

- LCSC codes re-verified one by one on lcsc.com (second pass); wrong ones replaced: NTC
  C95939 (10k B3950; the old code was a 22k resistor), 20k C25765, 12 MHz crystal C50430
  (10 pF load), THVD1450DGKR C2860896 (VSSOP-8: new land pattern `HK_VSSOP8_THVD1450`). All
  outputs regenerated with them.
- HK-ENC is new: the review's fit finding moved the driver off the unit.
- HK-MD-L: the encoder chip left the logic disc for HK-ENC; its place is the J9 ribbon pads.
  The clock moved (R20 west of XOUT, C20 on XIN, crystal unchanged), IOVDD pin 20 escapes
  through a via, and DE moved from GPIO8 to GPIO12 (pin 16, west corner, next to U4) so the
  three nets the router could not close are hand-routed (`md.rs preroute`). Firmware follows
  (`hk_md.rs`).
- The engine's Gerber set gained its own silk layers on 2026-11-27, which both exporters
  wrote as a second `.gbr` under one name; they are skipped, the silk drawn by handkit/pcb
  stays as GTO/GBO (11 files per board, `tests/board.rs` passes again).

### Second review fixes on the boards (2026-11-27)

- NTC: LCSC C95939 shows "Part not found" on lcsc.com. RT1 is now LCSC C525371 (RESI
  TCTR0402F10K0F3950T, 10k, B3950, 0402; page live 2026-11-27), second source C49247682 (R+O
  HNTC0402-103F3950FB, same values). Same B value: the firmware's NTC table is unchanged.
  Stock and price did not show in the page text.
- HK-ENC `board.json` now says 0.8 mm (was 1.6), its own name, the 6 x 1.5 mm magnet and how
  it mounts: the motor's own four M3 screws through HK-ENC and the 2.25 mm housing motor plate
  into the motor (board top 2.25 mm under the motor base), matching `actuator.json`.
- Rerun of all three boards after the change: HK-MD-L 72/72, HK-MD-P 86/86, HK-ENC 8/8 routed,
  ERC 0, DRC 0, airwires 0 on each; `cargo test -p handkit-pcb` passes.
- One 220 uF polymer per stack across HK-MD-P J1/J2, hand-soldered (BOM line `vm_polymer`),
  not on the board.

### Not verified (R5 boards)

- Nothing is built. No board has been ordered.
- The VSSOP-8, QFN-60, PDFN 3x3 and MT6701 land patterns are generic (from the package
  outlines, not from the vendors' recommended land drawings); the RP2354A exposed pad size and
  the third-party pinouts must be checked before ordering.
- CPL rotations against JLCPCB's part models; JLCPCB fees and extended-part fees (estimate in
  `docs/handkit/bom/README.md`).
- No gate resistors on HK-MD-P (DRV8300 drive strength straight to the FETs); ringing unknown.
- 0.3 m of ribbon for the SSI encoder link at 1.5 MHz (no series resistors, no RS-422: the
  firmware's frame checks are the guard).
- MT6701 MODE pin (U3 pin 2) left open on the internal pull-up; the datasheet default was not
  read.
- One autorouter joint on HK-MD-P (GND at 11.7, 17.85) changes layer without its via and is
  joined only through the GND pours of both layers (see GAPS PCB line).

---

## R3 (superseded hardware): HandKit carrier board

The board that carries the Raspberry Pi Pico 2, powers the 18 servos (SPEC revision R3: 13
STS3215 in the forearm, 5 SC09 in the palm on one cable) from one 6 V 20 A supply, drives three
half-duplex servo buses and two servo-bay fans, and reads five fingertip FSRs, the supply
voltage and the servo current. Designed entirely with ViaForm's PCB engine (`viaform-pcb`) from the Rust crate
`handkit/pcb`.

![Top](render/top.png)

## Rebuild

From the repo root:

```
CARGO_TARGET_DIR=target/hk-pcb cargo run --release -p handkit-pcb
CARGO_TARGET_DIR=target/hk-pcb cargo test --release -p handkit-pcb
python3 -I handkit/pcb/tools/bom.py
```

The first command rebuilds every file in this folder in about 5 s (3.4 to 4.5 s of autorouting). The
build is deterministic apart from the PNG renders, which go through macOS Quick Look
(`qlmanage`) and are skipped elsewhere.

Independent Gerber check (needs a venv with `pygerber` and `gerbonara`):

```
python3 -m venv /tmp/gv && /tmp/gv/bin/pip install pygerber gerbonara
/tmp/gv/bin/python -I handkit/pcb/tools/gerber_view.py docs/handkit/pcb/gerbers docs/handkit/pcb/render
```

## Files

| File | What |
|---|---|
| `board.json` | Contract for the CAD workstream: outline, M3 holes, every connector with position, body, height, pads and access direction, tallest parts, buck module area, mass estimate |
| `electrical.md` | Power and current budget, supply, fuse, wire gauge, FET thermals, bulk capacitance, bus circuit, 1 Mbps timing arithmetic, SCS vs STS protocol and registers, pin map |
| `assembly.md` | Soldering order, polarity, tools, three-stage smoke test, whole-hand wiring with servo ids |
| `handkit-carrier.kicad_pcb` | KiCad board (footprints, tracks, vias, zones, outline) |
| `handkit-carrier.vfpcb` | ViaForm native project |
| `handkit-carrier-gerbers.zip` | Fabrication bundle, Protel names (JLCPCB / PCBWay): GTL GBL GTS GBS GTP GBP GTO GBO GKO, PTH and NPTH drill |
| `gerbers/` | The same files unzipped |
| `handkit-carrier-bom.csv` | Board BOM grouped by value (42 lines, 64 parts) |
| `handkit-carrier-pos.csv` | Pick and place (Ref, Val, Package, PosX, PosY, Rot, Side) |
| `netlist.csv` | Every net with its pins |
| `link-geometry.json` | Engine `link.geometry` output (outline, holes, footprints) for the CAD link |
| `handkit-carrier.step`, `.stl` | Simple 3D model: board plate, holes as part of the outline only, parts as boxes, the Pico with its sockets and USB receptacle |
| `checks.json` | ERC, DRC, airwires, courtyard overlaps, silk placement, stats and the structural Gerber check of each file |
| `render/` | top, bottom (mirrored), populated, copper-top, copper-bottom, wiring (SVG + PNG); gerber-*.png from pygerber |

## Board

- 90 x 60 mm, 2 layers, 1.6 mm FR4, **2 oz copper (order option, required)**, four M3 holes
  (3.2 mm) 4 mm from each corner.
- 64 components (62 through-hole, R1 and R25 SMD on the bottom), 44 nets, 209 pads.
- Rules: clearance 0.2 mm, track 0.3 mm, via 0.7 / 0.35 mm, edge 0.3 mm.
- Power on zones and straps (VIN, V6S, GND_S), whole-board GND on both layers, 7 zones,
  6,991 mm2 of fill. Sized for 16 A in 2 oz copper (electrical.md section 4).
- 749 track segments, 2,112 mm of track, 69 vias.
- Tallest part 21 mm (Q1 with heatsink); see `board.json` for the list.

## Verified (numbers from `checks.json` and the tools)

- Autoroute: 129 of 129 connections, 0 failed, 0 rip-ups, 4.7 s.
- ERC 0 findings, DRC 0 findings, 0 airwires left.
- Courtyard overlap check (own code, bodies from the part library): 0 overlaps. Silk
  references: every one placed clear of pads, holes and other text.
- Gerber and Excellon structural check (own code): all 11 files pass (aperture defined before
  use, closed regions, coordinates, M02 / M30).
- gerbonara 0.13.0 parses all 11 files; the only warnings are on the two drill files ("G90
  header statement found after end of header", harmless). pygerber 2.4.3 renders top copper,
  bottom copper, top silk and top mask (render/gerber-*.png).
- PTH drill: 274 hits = 205 pads + 69 vias.
- Zip: `unzip -t` reports no errors.
- STEP: every #reference resolves (test `step_references_resolve`); 70 solids. STL 840
  triangles.
- `cargo test`: 3 tests pass (routed and clean board, STEP references, zip CRC).

## Not verified

- Not opened in KiCad, not uploaded to JLCPCB's viewer, not fabricated, not assembled, not
  powered.
- The engine has no schematic export: the schematic exists as the netlist (`netlist.csv`) and
  the code in `handkit/pcb/src/design.rs`, not as a `.kicad_sch`.
- Fan PWM driven at 3.3 V straight into the fan's pin 4 (Intel spec allows it; not tried on the
  chosen fan). The palm cable (900 mm, 8 loads on the thumb bus) is calculated, not measured.
- Mounting holes are milled circles in the outline layer (GKO); the NPTH drill file is empty.
  JLCPCB mills outline holes, but confirm in their viewer.
- Footprints drawn from typical drawings, not measured against the bought parts: Mini-SPOX
  header, buck module pin spacing, TO-220 heatsink clearance, 12 AWG lead fit in the 2.6 mm
  holes.
- Copper widths checked by hand against IPC-2221 (electrical.md section 4), not by a thermal
  simulation; the engine DRC has no current check.
- Electrical figures in `electrical.md` are calculated (FET Rds(on) at -6 V, SC09 bus pull-up
  level, return delay, op-amp offset); the list of what to measure is at its end.
- The 3D model is boxes; the board plate has no drilled holes.

## Decisions

- R3: the five SC09 sit in the palm and reach the board on one 900 mm 5264 lead through the
  wrist bore, at J18 on the thumb bus (no palm hub board: the servos' own pass-through boards
  chain them). Fingers bus is now 8 STS3215 (J10 to J13), thumb bus 8 (J14 id 13, J15 ids 15
  and 16, J18 the palm five), wrist 2.
- R3: two 4-pin fan headers J26, J27 on the buck 5 V. FAN_PWM GP13 (both fans, 25 kHz), tach
  GP14 and GP16 with the Pico pull-ups. Free pins left: GP17 to GP22.
- R3: firmware reads servo temperature (register 63) with the feedback; the timing still fits
  2 ms on every bus (electrical.md section 6).

- R2 power path for 16 to 20 A: J1 is two 12 AWG solder holes (no screw terminal), XT60 keyed
  plug on the leads, 20 A ATC fuse inline at the supply, SQP120P06-07L reverse-polarity P-FET
  (8.8 mOhm) with a clip heatsink, two 5 mOhm shunts in parallel, 2 oz copper. The rocker and
  e-stop NC #1 moved to the supply's AC input, so no switch carries the 6 V current. One supply on
  one rail (not split rails).
- Current sense is now 0.1 V/A (33 A full scale) on ADC2: the firmware constant (0.2 V/A in
  fw-core `isense_ma`) must change.
- Bus series resistors 100 ohm (were 220) for 12 servo loads on the fingers bus (R2); R3 leaves 8 loads per bus, more margin.
- Three buses (fingers UART0, thumb UART1, wrist PIO), pin map identical to
  `handkit/fw-pico/src/board.rs`.
- 74HC126 at 3.3 V; MCP6002 x40 low-side current amplifier; Pico on two 1 x 20 sockets.
- Thumb chain split 2 + 2 over J14 and J15; every finger chain stays under 3 A at the 110 N cap.

See `docs/handkit/bom/README.md` for the parts and the SPEC changes.
