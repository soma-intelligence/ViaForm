# Elbow cap envelope for CAD (option A, 12 HK-MD stacks)

Written 2026-11-27 by the electronics workstream for the CAD workstream, after the owner's
decisions of the same day: the hand gets a second motorised thumb axis, so there are **12
muscle units**, and the elbow cap stays **option A** (stacked HK-MD driver discs, one stack per
unit, no spare). Option B (two HK-CAP boards in the 20 mm cap) stays a documented alternative;
its envelope moved to `cap/envelope.md`.

Source of every number: `handkit/pcb/tools/actuator.py` (constants `CAP_*`, `LAYER_XY`,
functions `layer_fit` and `cap_heat`), written to `handkit/actuator.json` `elbow_cap`. Run
`python3 handkit/pcb/tools/actuator.py` after any change. Board geometry: `handkit/pcb/src/md.rs`.
Nothing here is built or measured; the fit is a geometric check, not a CAD layout.

## Name of the new unit

The twelfth unit is **TAB** (thumb abduction, CMC abduction). It is unit 12 everywhere:
`fw-core r5::UNIT_NAMES[11]`, `r5::TAB`, bus address 12, `actuator.json` `units` (entry 12,
8.5 mm spool, the same XING2 2207 + 6:1 cycloid + MT6701 + HK-MD as the finger units). The CAD
workstream already uses the same name (`handkit/cad/src/model.rs` `CMC_ABD`, "unit TAB"), so
no rename is needed. Placement of the TAB unit itself is a CAD decision: `actuator.json` says
thenar with OPP, possibly the palm under the index metacarpal. The electronics only need its
leads to reach the cap within 0.25 m (phases) and 0.3 m (encoder ribbon).

## Frame

Cap axis = forearm axis. In this page, **d** is the depth into the cap from its distal face
(the forearm side), in mm. In the section, x is along the 95 mm axis of the oval and y along
the 75 mm axis, origin on the axis, as in `actuator.json` `centres_in_layer_xy_mm`.
`actuator.json` places the cap at z = -80 to 20 along its own forearm axis (units start at
z = 20); the CAD frame may differ, so use d.

## Outline

| Item | Value |
|---|---|
| Shape | the forearm's proximal oval, extruded |
| Outer section | 95 x 75 mm |
| Inner section | 90 x 70 mm |
| Wall | 2.5 mm |
| Length | **100 mm** outside, 95 mm inside (85 mm with 11 units) |
| Arm length added | 80 mm over the old 20 mm cap |

## Layers along the axis

| Zone | d (mm) | Content |
|---|---|---|
| Distal wall or spider | 0 to 2.5 | open to the forearm: the fan air comes in here |
| Driver layer 1 | 2.5 to 17.5 | 3 stacks, centres as in the table below |
| Driver layer 2 | 17.5 to 32.5 | 3 stacks, mirrored in x |
| Driver layer 3 | 32.5 to 47.5 | 3 stacks |
| Driver layer 4 | 47.5 to 62.5 | 3 stacks, mirrored in x |
| Bank, hub, fuses | 62.5 to 89.5 | 6 x 3300 uF 25 V (16 x 25 mm, standing, 3 x 2 grid, 52 x 34 mm), brake chopper resistor (about 50 x 16 x 15 mm) on the wall, bus board with the 12 fuse clips (about 70 x 20 mm), Pico 2 hub on perfboard (about 55 x 35 x 10 mm) flat on the end plate side, XT60 |
| End plate | 89.5 to 97.5 | M20 x 1.5 gland, air vent |
| Proximal wall | 97.5 to 100 | |

Each driver layer is 15 mm: 12.5 mm of stack and 2.5 mm for its carrier and the lead exits.
15 mm is the electronics minimum. If the carrier needs more, each extra millimetre per layer
adds 4 mm to the cap.

## Driver stacks

One stack = HK-MD-L (logic disc) + HK-MD-P (power disc), 30 mm diameter, joined by the 1 x 13
1.27 mm header J8: **30 mm x 12.5 mm, 6 g**. Twelve stacks, 72 g in all.

Stack centres in each layer (x, y in mm):

| Slot | Layers 1 and 3 | Layers 2 and 4 (mirrored) |
|---|---|---|
| a | (-13.0, -16.5) | (13.0, -16.5) |
| b | (-13.0, 16.5) | (13.0, 16.5) |
| c | (17.5, 0.0) | (-17.5, 0.0) |

Two stacks sit on one side of the oval and one on the other. Every other layer is mirrored, so
the open crescent beside the single stack alternates side and the air zigzags past every disc.
Fit (`layer_fit`): smallest radial gap from a stack edge to the 90 x 70 inner oval **1.4 mm**,
smallest gap between two stacks of a layer **3.0 mm**.

**CAD note:** `actuator.json` gives the centres of layers 1 and 3 in
`centres_in_layer_xy_mm` and the flag `odd_layers_mirrored_in_x: true` (odd in zero-based
layer index, so layers 2 and 4 here). `handkit/cad/src/model.rs` reads the centres but not the
flag yet, so it would stack the layers straight. Straight stacking still fits, but it closes
the zigzag and leaves the air one straight crescent.

Suggested bus address per slot (a, b, c), from the forearm side:

| Layer | a | b | c |
|---|---|---|---|
| 1 | 8 OPP | 12 TAB | 6 FPL |
| 2 | 7 EPL | 1 FDP2 | 2 FDP3 |
| 3 | 3 FDP4 | 4 FDP5 | 5 EDC |
| 4 | 9 WFX | 10 WDV | 11 PRO |

The address is in each firmware image (`HK_MD_ADDR=1..12`), not in the hardware, so this order
only shortens the thenar leads (OPP, TAB) and FPL. Any stack can take any address.

## Faces of a stack and where the wires solder

Disc coordinates: 30 x 30 mm box, origin at its corner, centre (15, 15).

| Face | Pads | Position | Wire |
|---|---|---|---|
| HK-MD-L outer face | J9 encoder ribbon (6-way, 1.27 mm) | centre (15, 15) | 6-way 28 AWG ribbon to HK-ENC J10, at most 0.3 m |
| HK-MD-L outer face | J6 bus in, J7 bus out (6-way each) | (15, 24.6), (15, 27.0) | RS-485 ribbon: 5V, GND, A, B, RUN, GND |
| HK-MD-L outer face | JP1 termination jumper | (6.6, 19.0) | closed on the last stack of the chain only |
| HK-MD-P outer face | J1 12 V, J2 GND | (15, 17.4), (15, 20.6) | 18 AWG pair from its fuse on the bus board; the 220 uF polymer capacitor also solders across J1/J2 |
| HK-MD-P outer face | J3, J4, J5 phases A, B, C | (27.6, 14.8), (2.4, 14.8), (15, 27.6) | 3 x 18 AWG silicone to the motor, at most 0.25 m, twisted |
| both discs | 4 x 3.2 mm holes | (7, 7), (23, 7), (7, 23), (23, 23) | mounting |

All wires are soldered to pads. There is no mating connector on a stack, so there is no
connector clearance, but every stack is wired before it goes into the cap.

Proposed orientation: HK-MD-L toward the forearm, HK-MD-P toward the end plate, and the disc's
+y side (J5, J6, J7) turned outward to the wall, so the leads leave straight into the wall gap.
The in-plane rotation is otherwise free.

## Mounting (proposal)

The layers are mirrored, so the stacks of two layers are not coaxial and a rod cannot run
through the stacks of all four layers. Proposal:

- One printed carrier per layer, 2.0 mm, on the proximal side of its three stacks. It touches
  each stack only along the two diagonals through its holes, so the phase pads (mid-edges) and
  the 12 V pads (centre) stay free and their leads bend out in the 2.5 mm gap.
- Each stack: two diagonal M3 screws through its holes into heat-set inserts in the carrier.
- The four carriers slide on three axial ribs of the cap shell (or three M3 rods at the wall,
  outside the stack circles) and are kept 15 mm apart by spacer steps on the ribs.
- The carrier leaves the crescents and the four axial channels below open for air and leads.

The CAD may use another fixing. The electronics constraints are: no metal within 1 mm of a
pad, nothing over J1 to J5, J6, J7, J9 and JP1, and the air path through every layer kept.

## Cable exits

Free space through all four layers (the same in mirrored and straight layers): four axial
channels **12 mm in diameter at (+-35, +-12)**, between the stacks and the wall. Each layer also
has one crescent about 22 mm wide beside its single stack, on alternating sides.

| What | From | To | Route |
|---|---|---|---|
| Phase leads (3 x 18 AWG per unit) and encoder ribbon (6-way) | each stack | its unit in the forearm or thenar | distally through the axial channels (layer 1 leads leave directly), through the open distal face. Layers 2 to 4 send 9 units' leads through the four channels: about 14 mm2 per unit, so 2 or 3 units per channel. CAD to check the fill |
| 12 V pairs (2 x 18 AWG per stack) | fuse strip on the bus board | J1 / J2 of each stack | distally from the bank zone through the same channels |
| RS-485 ribbon | hub | the stacks in chain order | hub, layer 4, layer 3, layer 2, layer 1, at most 30 mm of stub per stack; JP1 closed on the last stack (layer 1) |
| 12 V 10 AWG pair, USB-C, e-stop pair | supply box and host | XT60 and hub | through the single M20 gland in the end plate, about a 10 mm bundle |

Cooling air: the forearm's two 40 mm fans (mandatory) push air from the forearm into the cap,
through the layers and out through a vent in the end plate. The vent must not be smaller than
the fans' outlet. Heat in the cap (`cap-thermal.md`): 18.9 W continuous worst case, 28.5 W
average over the SPEC catch cycle, 79.2 W for the 1.6 s burst. Board target under 85 C; the
driver derates from 100 C.

## Masses (estimates, `actuator.json` `elbow_cap.mass_g_estimate`)

| Part | g |
|---|---|
| 12 stacks | 72 |
| Bank | 66 |
| Chopper | 35 |
| Hub and fuses | 42 |
| Bus board and wiring | 45 |
| Cap shell, carriers | CAD |

## Open for CAD

- The TAB unit's position, and whether OPP and TAB both fit in the thenar.
- The lead fill in the four axial channels (9 units plus 12 V pairs for the layers 2 to 4).
- Applying the layer mirroring (`odd_layers_mirrored_in_x`).
- The carrier and its fixing, if it needs more than 2.5 mm per layer.
- `handkit/cad/src/bought.rs` still writes "11 x 10 A fuses" in the bank layer spec; there
  are 12.
