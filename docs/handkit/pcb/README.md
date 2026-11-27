# HandKit carrier board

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
