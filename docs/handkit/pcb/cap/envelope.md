# HK-CAP envelope for CAD (option B)

Written 2026-11-27 by the electronics workstream for the CAD workstream. Option B is **not**
the default: option A (12 HK-MD stacks in a 100 mm cap, `../cap-envelope.md`,
`handkit/actuator.json` `elbow_cap`) stays, by the owner's decision of the same day. Moved here
from `../cap-envelope.md` when that page became the option A envelope. Use this page only to draw
B as a variant. Source of every number: `handkit/pcb/src/cap.rs` (`board_outline`, `POSTS`,
`board_parts`, `tile`) and `handkit-cap heights`.

## Frame

Board top view, millimetres, origin at the bounding box corner, +x right, +y down. "Top" is the
F.Cu face (MOSFETs, phase pads, bulk capacitors). "Bottom" is the B.Cu face (RP2354A, gate
driver, transceiver).

## Outline (one board, two identical boards per hand)

| Item | Value |
|---|---|
| Body | x 6 to 70, y 0 to 44 (64 x 44) |
| Ears | x 0 to 6 and x 70 to 76, y 18 to 26 (6 x 8 each) |
| Overall | 76 x 44 |
| Thickness | 1.6 (six layers, 1 oz) |
| Polygon | (6,0) (70,0) (70,18) (76,18) (76,26) (70,26) (70,44) (6,44) (6,26) (0,26) (0,18) (6,18) |

## Posts (the only mechanical fixings)

| Post | Net | Centre | Hole | Pad |
|---|---|---|---|---|
| P1 | VM (12 V) | (3, 22) | 3.2 plated | 5.4 round, both faces |
| P2 | GND | (73, 22) | 3.2 plated | 5.4 round, both faces |

Brass M3 standoffs between the two boards carry the supply. The supply pair ends in M3 ring
lugs on the outer faces. P1 is live: any metal it passes through (the thermal plate) needs an
insulating sleeve and at least 1 mm clearance.

## Part heights above each face

| Face | Tallest | Height | Where (per tile, 6 tiles per board) |
|---|---|---|---|
| Top | C8 polymer 100 uF (7343) | 3.1 | tiles 1-3: (24.8, 12.85), (46.13, 12.85), (67.47, 12.85); tiles 4-6: (8.53, 31.15), (29.87, 31.15), (51.2, 31.15); body 4.3 x 7.3, long side along y |
| Top | shunts RS1, RS2 (1206) | 1.6 | y about 9.6 (top row) and 34.4 (bottom row) |
| Top | everything else | 1.1 or less | |
| Bottom | D1 TVS (SMA) | 2.3 | tiles 1-3: (24.2, 1.65), (45.53, 1.65), (66.87, 1.65); tiles 4-6: (9.13, 42.35), (30.47, 42.35), (51.8, 42.35); body 4.3 x 2.6 (pads span 5.5), long side along x |
| Bottom | DRV8300 (TSSOP-20) | 1.2 | under the MOSFETs of each tile |
| Bottom | everything else | 1.1 or less | |

So: top envelope 3.1 over six 4.3 x 7.3 spots and 1.6 elsewhere; bottom envelope 2.3 over six
5.5 x 2.6 spots and 1.2 elsewhere.

## Connections (where the wires leave)

| What | Face | Where | Notes |
|---|---|---|---|
| Motor phases | either (plated, 1.3 hole, 2.4 pad) | three per tile at the long board edges: y 5.6 (tiles 1-3), y 38.4 (tiles 4-6) | 18 AWG silicone leads; solder from the top face |
| Encoder cable | either (5 plated holes, 1.27 pitch) | one row per tile next to the centre band: y 19.9 (tiles 1-3), y 24.1 (tiles 4-6) | 3V3, DO, GND, CLK, CSN |
| RS-485 bus in / out | bottom | J1 centre (27.33, 22), J2 centre (48.67, 22); 6 pads 0.8 x 1.6 at 1.27, row 7.6 x 1.6 | 28 AWG ribbon: 5V, GND, A, B, RUN, GND |
| Bus termination | bottom | R1 (38, 22), solder jumper JP1 (40.4, 22) | close JP1 on the last board only |
| Supply | both | P1, P2 posts | ring lugs |
| SWD, RUN, BOOT test pads | bottom | west edge of each tile | program before assembly |

## Stack with the thermal plate (proposal, not checked)

The two boards face each other bottom to bottom, with one aluminium plate between them. Each
bottom face sits on a gap pad.

| Layer (from outside in) | Thickness |
|---|---|
| CAP-A top parts (C8) | 3.1 |
| CAP-A board | 1.6 |
| gap pad (2.0 mm, 3 W/mK class, compressed about 20 %) | 1.6 |
| aluminium plate | 3.0 |
| gap pad | 1.6 |
| CAP-B board (turned over) | 1.6 |
| CAP-B top parts (C8) | 3.1 |
| **Total** | **15.6** |

- Board to board (bottom face to bottom face): 6.2. The M3 standoffs on P1 and P2 are that long.
- Plate: same outline as the body (64 x 44), holes at the posts: P2 may touch (GND), P1 needs
  an insulating sleeve (live 12 V).
- Plate pockets 1.0 deep on each face over the six D1 spots of the board on that face (2.3 tall
  part against a 1.6 pad gap). CAP-B is turned over, so its D1 spots are mirrored in x
  (x' = 76 - x).
- Plate slot over the centre band, x 20 to 56, y 19.5 to 24.5, through: the bus ribbons (J1,
  J2), R1 and JP1 are on the bottom faces and leave through it.
- Heat path: the MOSFETs are on the top face; their heat reaches the bottom through the
  drain copper, the In1 GND and In4 VM planes and the via fields. The plate must then reach
  the cap shell or the fan air (28.5 W average for the pair with 12 channels, 79 W for 1.6 s bursts,
  `../cap-thermal.md`). Not modelled.
