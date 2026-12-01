# HandKit R5 elbow cap: drivers and 12 V power

Written 2026-11-27 by the electronics workstream after two independent reviews
(`docs/handkit/review/electronics.md`, `electronics-2.md`). Nothing here is built or measured.
The first layout (a driver bay off the hand) broke SPEC 4T ("controller inside the forearm or
elbow cap") and is superseded. The cap's envelope for the CAD workstream is
`handkit/actuator.json` `elbow_cap` and `cap-envelope.md`.

Update 2026-11-27 (owner decision): the hand gets a second motorised thumb axis, TAB (thumb
abduction), so there are 12 units and 12 HK-MD stacks. Option A stays the design and the cap
grows to four driver layers (100 mm).

## Choice: option A, the existing stacks in a lengthened cap

The second review offered two ways:

- **A (chosen)**: the existing HK-MD stacks (HK-MD-L + HK-MD-P, 30 mm discs, 12.5 mm) in a
  lengthened elbow cap, 3 per 15 mm layer, 4 layers: 12 stacks for 12 units, no spare. (With
  11 units it was 4 per layer, 3 layers, one spare. Twelve stacks would fill that grid and close
  the air path, so the cap takes a fourth layer instead.)
- B: two 64 x 44 mm boards carrying six channels each (12) inside the 20 mm cap.

A reuses three routed boards at 0 ERC, 0 DRC, 0 airwires (rebuilt 2026-11-27 after the change
to 12 units: HK-MD-L 72/72, HK-MD-P 86/86, HK-ENC 8/8). The cost of A is length: the cap is
100 mm (z = -80 to 20, 80 mm more arm than the old 20 mm cap; it was 85 mm with 11 units).

B routes clean on six layers since 2026-11-27 (ERC 0, DRC 0, 0 airwires, `cap/README.md`), but
it needs six-layer boards and an aluminium plate between the two boards for its heat
(`cap-thermal.md`). B stays the documented alternative.

Losses per channel and for the whole cap at the SPEC duty cycle: `cap-thermal.md`. RS-485 slot
jitter bound: `rs485-jitter.md`.

## What sits in the cap

| Layer (from the forearm side) | Length | Content |
|---|---|---|
| Drivers | 4 x 15 mm | 12 HK-MD stacks, 3 per layer (two on one side, one on the other; every other layer mirrored so the open corners alternate and the air zigzags). Smallest stack-to-wall gap 1.4 mm, stack to stack 3.0 mm |
| Bank, hub, fuses | 27 mm | 6 x 3300 uF 25 V (16 x 25 mm, 3 x 2 grid) = 19.8 mF, the brake chopper (TLV7011 + FET + 1 ohm 50 W), the bus board with 12 x 10 A ATO fuses on clips (its ground plane is the star point), the Pico 2 hub with its RS-485 transceiver |
| End plate | 8 mm | M20 gland, XT60, USB-C, e-stop pair |

Per unit, inside the arm: three 18 AWG phase leads (at most 0.25 m, 6 mOhm with the crimp,
twisted) and one 6-way ribbon to HK-ENC (at most 0.3 m, apart from the phase leads). Each
stack gets one 220 uF polymer capacitor across HK-MD-P J1/J2 (review 2 finding 9).

Crossing the elbow: one 10 AWG 12 V pair (1.5 m to the supply box, 10 mOhm loop), a USB-C
cable and the e-stop pair, about a 10 mm bundle in the M20 gland.

```
 AC --- RSP-750-12 --- ideal diode --- e-stop relay ===(10 AWG, 1.5 m)=== XT60 --- cap bus board
        (supply box, off the hand)                                              |
                        +---------------+----------------+---------------------+
                        |               |                |
                  6 x 3300 uF     brake chopper     12 x 10 A fuses --- HK-MD stacks
                  (19.8 mF)       15.0 / 14.5 V     (star ground)       (+220 uF each)
```

## Under-voltage (review 2 finding 1)

Five units closing together used to collapse the bus to the 9 V trip with only 10 % more
rotor inertia, a sixth unit or 50 mOhm in the supply path. Four layers now:

1. **Bank in the cap** next to the drivers, short leads (6 mOhm instead of 25 per phase).
2. **Foldback in every driver** (`fw-core r5::driver`): the motoring current limit falls
   from 10 V to zero at 8 V. A sagging bus sheds load instead of collapsing. Braking current
   is not cut (it lifts the bus).
3. **Ride-through**: under 7 V the bridge is off without a fault (flag `UNDERVOLT`), with no
   re-homing (the logic runs on the hub's 5 V), and the unit resumes above 7.5 V. A sag never
   latches a fault or drops a catch.
4. **Hub budget** (55 A, `fw-core r5::hub`) in the SIL loop. Its estimate now counts the
   rotor's shaft power (Kt iq w), which the old tendon-power estimate missed.

SIL (`fw-core tests/r5_loop.rs`: units close fully together then open together, hub in the
loop, frames through each driver's `bus::Rx`, supply ideal at 62.5 A behind a diode):

| Case | Bus min..max | Slowest closure within 0.5 mm | Supply peak |
|---|---|---|---|
| 5 units, nominal, elbow bus (20 mOhm path) | 10.78..15.01 V | 34.3 ms | 61.1 A |
| J x 1.1 | 10.67..15.02 V | 34.9 ms | 62.5 A |
| 6 units | 10.36..15.04 V | 34.6 ms | 62.5 A |
| 50 mOhm supply path | 9.37..15.01 V | 35.2 ms | 52.5 A |
| **6 units, 2 x J and 50 mOhm together** | **9.33..15.02 V** | 39.8 ms | 53.3 A |
| same without the hub (foldback alone) | 9.33..15.02 V | 39.8 ms | 53.3 A |
| 7 units (five flexors, OPP, TAB) | 9.96..15.04 V | 35.0 ms | 62.5 A |
| 7 units, 2 x J and 50 mOhm together | 9.24..15.03 V | 40.9 ms | 55.2 A |
| first layout's bay bus (10 mOhm path), for reference | 11.44..15.02 V | 34.2 ms | 56.2 A |

In every case no unit reaches the 8 V foldback zero or the 7 V ride-through threshold: in the
worst combined case there is 1.3 V to the foldback zero and 2.3 V to ride-through. The hub
budget changes the J x 1.1 and 6-unit cases (bus minimum up 0.7 V) but not the 50 mOhm case,
where the foldback does the work.

## Regeneration (first review finding 1)

1. Ideal diode in the supply box: regeneration never reaches the RSP-750's output.
2. Firmware limit (`regen_limit`): above 14.5 V the braking q current falls to zero at
   16.5 V and up to 20 A of d current burns the energy in the copper; trip at 18 V.
3. Brake chopper in the cap, on at 15.0 V, off at 14.5 V. With the short leads less energy
   burns in the copper, and the chopper now switches in the SIL: 1.1 to 2.2 J per
   close-and-open cycle of five or six units, bus maximum 15.0 V. Review 2 was right that the
   old "dead driver" rationale did not hold (an open bridge cannot regenerate below the bus:
   4.4 V line back-EMF at 850 rad/s). Its job is to clip the bus at 15 V on every hard brake.

## Fusing, ground, heat

- One 10 A ATO fuse per stack (Littelfuse 0287010.PXCN, LCSC C142683) on the bus board.
- Star ground on the bus board. The bus ribbon (5V, GND, A, B, RUN, GND) carries signal ground
  only. HK-ENC's ground is isolated from the motor frame (CAD note in `actuator.json`).
- Heat in the cap (12 channels, `cap-thermal.md`): 18.9 W continuous worst case (seven units
  holding at 12 A, five idle), 28.5 W average over the SPEC catch cycle, 79 W for the 1.6 s
  burst. The forearm's two 40 mm fans (mandatory) pull air through the cap to a vent in the
  end plate.

## RS-485 bus with 12 drivers

- Addresses 1 to 12 in `fw-core r5::UNIT_NAMES` order; TAB is 12, so units 1 to 11 keep their
  addresses. The address is compiled into each image (`HK_MD_ADDR=12`); a build with an
  address outside 1..=12 does not compile.
- Daisy chain: hub, then the stacks layer by layer from the end plate side, 6-way 1.27 mm
  ribbon in and out of each HK-MD-L (5V, GND, A, B, RUN, GND), 120 ohm termination at the last
  stack. Suggested address per layer (from the forearm side): 8, 12, 6 / 7, 1, 2 / 3, 4, 5 /
  9, 10, 11, so the thenar units (OPP, TAB) and FPL have the shortest leads.
- One cycle: 174-byte SETPOINTS (290 us), 20 us to slot 1, 11 x 45 us to slot 12, its 37 us
  reply and a 10 us turnaround: 852 us of the 1 ms period (784 us with 11). The hub keeps
  148 us for the host link and its 1 kHz loop (not measured on the Pico 2). Slot timing with 12 drivers: neighbours 1.0 us apart at most,
  no lost control tick (`rs485-jitter.md`).

## Not verified

- The RSP-750-12 overload mode (constant current or hiccup) and its transient response; the
  model is an ideal source clamped at 62.5 A behind 20 or 50 mOhm.
- The LM74700 + BSC010N04LS6 under 60 A pulses (SOA, drop).
- No wiring inductance or capacitor ESR in the bus model.
- The cap's thermal behaviour (no model, no measurement); the 3-per-layer fit is a geometric
  check, not a CAD layout.
- The hub's time per 1 ms cycle (148 us left with 12 units).
- Prices of the bank, chopper, polymer capacitors, fuse clips, XT60 and gland (see
  `docs/handkit/bom/bom.csv`).
