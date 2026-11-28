# HK-CAP (option B of the elbow cap): routed, not the default

Written 2026-11-27 by the electronics workstream. **Option A stays the design.** Option A (12
HK-MD stacks in the 100 mm cap, `../power.md`, `envelope.md`, `handkit/actuator.json`
`elbow_cap`) is still the default, confirmed by the owner when the hand went to 12 units. Option B now routes clean (ERC 0, DRC 0, 0 airwires on the full board), but it needs
six copper layers and a conducted heat path. Choosing B is an owner decision (cost, cap size,
thermal plate). The CAD envelope for B is in `envelope.md` (this folder).

Source: `handkit/pcb/src/cap.rs`, `src/bin/cap.rs`. Commands (all with
`CARGO_TARGET_DIR=target/hk-pcb cargo run --release -p handkit-pcb --bin handkit-cap --`):

| Argument | What it does |
|---|---|
| (none) | routes the tile, copies it six times, routes the shared nets, writes this folder |
| `tile` | routes one tile, prints its checks, writes F.Cu, B.Cu and In2.Cu views to `target/hk-pcb/tile` (`HK_ISLANDS=<net>` also prints the pads of each copper island of that net) |
| `place` | placement check only |
| `pads` | pad map of the tile (reference, pad, net, x, y, size, layers) |
| `heights` | part heights per side, tallest first |

## Design

- One board design, ordered twice (CAP-A, CAP-B): 64 x 44 mm body plus two 6 x 8 mm ears, so
  76 x 44 mm overall, 1.6 mm, six layers, 1 oz copper, ENIG.
- Six channel tiles per board (21.33 x 21 mm, three per row, the lower row turned 180 deg), so
  12 channels on two boards, one per muscle unit since TAB (the second motorised thumb axis)
  made 12 units on 2026-11-27. There is no spare channel any more.
- Each tile is a complete HK-MD channel with the same circuit and the same RP2354A pin map as
  HK-MD-L/P. `hk_md` runs unchanged. On the board, firmware phase A drives DRV8300 channel C
  (the west MOSFET column) and phase C drives channel A. The swap uncrosses the PWM fan-out.
  It is a relabel of the phase pads, with no firmware change.
- A 2 mm centre band carries RS-485, RUN and 5 V. Plated M3 posts P1 (VM, x = 3, y = 22) and
  P2 (GND, x = 73, y = 22), 3.2 mm drill in a 5.4 mm pad, join the two boards and take the
  supply ring lugs.
- Encoder cable: five plated holes per tile (J9, 1.27 mm pitch: 3V3, DO, GND, CLK, CSN), soldered
  from either face.

## Layers

| Layer | Use |
|---|---|
| F.Cu | power stage, phase pads, shunts, amplifiers, bulk capacitor; GND pour |
| In1.Cu | GND plane |
| In2.Cu | signals (router) |
| In3.Cu | signals (router) |
| In4.Cu | split plane: VM under the power half of each tile (y < 10 and a 1 mm west strip), 3V3 under the logic half, VM across the band and the ears |
| B.Cu | RP2354A, clock, LDO, transceiver, gate driver; GND pour |

Four layers do not route: with a GND and a VM plane, about 30 of 140 connections per tile
failed (the router does not respect zones on a layer it routes, so VM on In2 needs keepouts,
which leaves one routable window). Six layers are needed. That is a JLCPCB 6-layer order (cost
not checked).

## Results (last run 2026-11-27)

| Check | Tile (one channel) | Board (6 tiles, shared nets) |
|---|---|---|
| Connections routed by the router | 97 of 97 (after the hand copper) | 41 of 41 |
| ERC | 0 | 0 |
| DRC | 0 | 0 |
| Airwires | 0 | 0 |
| Placement problems | none | none |

Board totals (`checks.json`): 354 components (289 assembled), 259 nets, 3344 tracks
(3447 mm), 557 vias, 58 zones. Gerbers (inner layers G1 to G4), drills, JLCPCB BOM and CPL,
KiCad and ViaForm files and the netlist are in this folder. The PNG renders are Quick Look
thumbnails and crop the board to a square; the SVGs show the whole board.

How the tile was closed: the U1 corner (RP2354A QFN-60 with its regulator, clock and
transceiver, about 9 x 9 mm) is hand-routed in `tile_preroute`. The router takes short
connections first and cannot free a connection once fixed copper blocks it, so every link it
failed was laid by hand: VREG_LX, DVDD, the 3V3 links around the QFN (pins 1, 11, 49, 53),
TXD, RXD, DE, BOOT, VSENSE, VREF, both shunt sense lines, SWD and RUN (three nested B.Cu lanes),
the GND fan-outs of the amplifiers and decoupling capacitors, GHC and XO_Y. Parts moved for
it: R5 and R6 (VSENSE divider) beside each other south of R21, R21 and C31 turned 180 deg, C22
turned 180 deg, C24 moved next to L1 on the DVDD node, TP1 and TP3 swapped, TP4 east of the
QFN, C8 0.05 mm south, the posts' pads 5.6 to 5.4 mm (edge clearance on the ears).

## Thermal path

B puts 26 W average (77 W in a catch burst) on two boards (`../cap-thermal.md`). Air alone
gives a 58 to 155 K board rise, so B needs a conducted path: one aluminium plate between the
two boards, both bottom faces against it through gap pads. The geometry is in
`envelope.md`. Not checked: ViaForm has no thermal solver (GAPS).

## Open points

- Cost of six layers versus option A's three 2-layer boards: not checked.
- Gap pad, plate and the plate's own path to the cap shell or the fan air: sized by hand only.
- SWD and BOOT test pads are on the bottom face, so they are reachable before the boards go on
  the plate only (program and test each board first).
- The `hk_md` firmware is unchanged; the interrupt timing fix (`../rs485-jitter.md`) applies to
  B as it does to A.
