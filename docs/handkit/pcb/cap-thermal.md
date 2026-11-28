# Elbow cap: driver losses and heat

Written 2026-11-27 by the electronics workstream. This is a hand estimate. Nothing is built or
measured, and ViaForm has no thermal solver (GAPS). Updated the same day for 12 channels (TAB,
the second motorised thumb axis, added by the owner); the 11-channel figures are given in
brackets where they changed. The numbers come from `handkit/pcb/tools/actuator.py`
(`cap_heat`, written to `actuator.json` `elbow_cap.heat`).

## Inputs

| Quantity | Value | Source |
|---|---|---|
| Bus | 12 V | `actuator.json` supply |
| PWM | 20 kHz, centre aligned | `fw-core r5::driver::F_PWM` |
| MOSFET R_DS(on) | 4.4 mOhm max at 10 V, x 1.5 hot = 6.6 mOhm | DMN3008SFG datasheet via `docs/handkit/review/electronics.md` |
| MOSFET Qg | 86 nC at 10 V, gate drive at 12 V | same |
| Edges | 20 ns rise + 20 ns fall (the review saw about 1 V/ns, so 12 ns; 20 ns is margin) | review |
| Dead time | 200 ns (DRV8300) + 200 ns (`hk_md` PWM), body diode at 0.8 V | `hk_md.rs` header |
| Shunts | 2 x 2 mOhm, low side, phases A and B | netlist |
| Logic | RP2354A, LDO, INA181 x 2, THVD1450: 0.25 W | estimate |
| Currents | 12 A continuous, 34 A peak (phase amplitude), I2t window 1.6 s | `actuator.json` driver, `r5::limits::I2T_PEAK_S` |

Conduction does not depend on duty: each phase current flows through either the high-side or
the low-side FET, so the bridge dissipates R_DS x (i_a^2 + i_b^2 + i_c^2) = 1.5 x I^2 x R_DS.
The worst holding angle puts I in one phase and -I/2 in the other two.

## Per channel

| Loss (W) | Idle (1 A) | Hold, 12 A | Peak, 34 A |
|---|---|---|---|
| I2R in the six MOSFETs | 0.01 | 1.43 | 11.44 |
| I2R in the shunts | 0.00 | 0.18 | 1.45 |
| Switching (0.5 V I t f, three legs) | 0.01 | 0.12 | 0.33 |
| Body diode in the dead time | 0.03 | 0.31 | 0.87 |
| Gate charge (6 Qg Vg f) | 0.12 | 0.12 | 0.12 |
| Logic | 0.25 | 0.25 | 0.25 |
| **Channel total** | **0.42** | **2.40** | **14.46** |
| Hottest FET at stall (fixed angle: one leg carries I) | | 0.95 | 7.63 |

For reference, the motor copper in the arm is 5.4 W at 12 A and 43.4 W at 34 A, per unit. That
heat is not in the cap.

## SPEC duty cycle

SPEC 4T: each catch is held at least 1 s. The worst case used here is stricter: one catch every
10 s, the five flexors (FDP2 to FDP5, FPL) at the 34 A peak for the full 1.6 s I2t window, then
holding at 12 A for the remaining 8.4 s. Two more units hold at 12 A (for example OPP and TAB
holding the thumb), and five units idle (with 11 channels: one more held, five idle).

| | Power |
|---|---|
| One flexor channel, average over the 10 s cycle | (1.6 x 14.46 + 8.4 x 2.40) / 10 = **4.3 W** |
| Whole cap, average | 5 x 4.3 + 2 x 2.4 + 5 x 0.42 = **28.5 W** (26 W) |
| Whole cap, during the 1.6 s burst | 5 x 14.46 + 2 x 2.4 + 5 x 0.42 = **79.2 W** (77 W) |
| Whole cap, continuous worst case (seven units holding at 12 A, five idle) | 7 x 2.4 + 5 x 0.42 = **18.9 W** |

The brake chopper resistor (2.2 J per close and open cycle) and the bus bank ripple come on top.
They sit on the cap wall, not on the driver boards.

## What this means for each option

Air: the forearm's two 40 mm fans move air from the forearm into the cap. The forearm motors
(32.4 W) heat that air by about 5.5 K, and the cap's 28.5 W add about 4.8 K more (5.9 W/K of
airflow, `actuator.json` thermal). The board-to-air step is the large one. It scales with the
wetted copper area, at h = 15 to 40 W/m2K for slow forced air:

| | Wetted area | Board rise over the air at 28.5 W (h = 15 / 25 / 40) |
|---|---|---|
| A: 12 stacks, 24 discs of 30 mm, both faces | 0.034 m2 | 56 / 34 / 21 K |
| B: two 64 x 44 mm boards, both faces | 0.011 m2 | 173 / 104 / 65 K |

A keeps the same rise as with 11 stacks: the twelfth stack adds its own area with its heat.
The 3-per-layer grid leaves 3.0 mm between stacks and 1.4 mm to the wall, and every other
layer is mirrored, so the air zigzags past both faces of every disc (`cap-envelope.md`). The
1.4 mm wall gap is the narrowest air path; it is a geometric check, not a flow model.

- **A** stays under the 85 C board target if the air in the cap is under about 45 C and the
  fans run (h of 25 or more).
- **B** cannot stay on air alone. Each board needs a heat path into an aluminium part: a gap
  pad from the bottom face (or the MOSFET side) to the end plate or to a finned plate. Below
  about 1 K/W per board, the rise stays under about 15 K at 14 W per board.
- The burst is short. A 21 x 21 mm tile stores about 1.8 J/K in its FR4 and copper, plus about
  0.6 J/K in its parts. The 1.6 s burst (23 J) raises the tile by about 10 K before any cooling.
  The hottest FET at stall (7.6 W for 1.6 s) depends on its pad copper and needs a transient
  check. The firmware derates from 100 C on the NTC (`actuator.json` thermal).

## Option B heat path (added 2026-11-27, after HK-CAP routed clean)

Proposal, drawn in `cap/envelope.md`: the two boards face each other bottom to bottom, with a
3 mm aluminium plate between them and a 2 mm gap pad (3 W/mK class, compressed to 1.6 mm) on
each side. Hand numbers per board (about 2.6e-3 m2 of pad after the band slot and the D1
pockets):

| Step | Estimate |
|---|---|
| Gap pad, 1.6 mm at 3 W/mK | 0.2 K/W |
| Board, top face to bottom face: FR4 alone 2 K/W; the via fields (about 90 per tile) and the In1 / In4 planes bring it to about 0.3 to 0.6 K/W | 0.3 to 0.6 K/W |
| Board to plate, total | 0.5 to 0.8 K/W |
| Rise at 14.3 W per board (28.5 W average for the pair) | 7 to 11 K |

That meets the 1 K/W per board target above. The plate then carries 28.5 W average (79 W for
1.6 s) to the cap shell or the fan air, which is not sized here. None of this is modelled:
ViaForm has no thermal solver (GAPS).

