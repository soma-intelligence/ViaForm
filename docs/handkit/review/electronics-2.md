# HandKit R5 electronics: second independent review

2026-11-27. Re-review of the fixes claimed after `docs/handkit/review/electronics.md`
(`docs/handkit/pcb/README.md`, `power.md`, `docs/handkit/firmware/README.md`,
`docs/handkit/bom/actuator-choice.md`, `handkit/actuator.json`). Nothing in the repo was
changed: tests and board builds ran with their target directories and outputs in a scratch
folder. Extra simulations used the repo's own `fw-core` driver and plant code through a
separate scratch crate (path dependency), so the numbers below come from the same model the
workstream uses, with only the scenario changed.

## Summary

| # | Severity | Finding |
|---|---|---|
| 1 | Blocking | The 10.91 V bus minimum is a knife edge. Five units closing together brown the bus out (latched under-voltage fault on all five) at +10 % rotor inertia, with a sixth unit, with 50 mOhm in the supply path, or with the old 29 A supply |
| 2 | Blocking | SPEC 4T says the controller "must fit inside the forearm or elbow cap". The driver bay is outside. It was not impossible: the existing stacks fit a lengthened elbow cap, and a denser board fits the current one |
| 3 | High | RS-485 receive parser in `hk_md.rs` locks onto the other units' STATUS frames: at best every other SETPOINTS frame is decoded |
| 4 | High | 1.2 m single-ended SSI encoder ribbon in a bundle with 33 PWM leads, and the firmware commutates on a stale angle for up to 20 bad frames |
| 5 | High | Impact tendon peak is 137.9 N against the 90 N cap. The test was changed to check a 225 N physical bound instead of the cap |
| 6 | Medium | HK-ENC geometry disagrees between `board.json` and `actuator.json`. The 44 mm "hard limit" unit becomes 44.2 mm |
| 7 | Medium | Cable through the single elbow gland: 33 x 18 AWG + 11 ribbons, about 15 mm solid, 19 to 20 mm as a real bundle. The leads double the phase resistance |
| 8 | Medium | Supply margin rests on unmodelled behaviour: the hub budget is not in the SIL loop, and the RSP-750 overload mode was not read |
| 9 | Medium | HK-MD-P still has only 3 x 10 uF of local VM capacitance |
| 10 | Low | Chopper never switches in any case run. Its "dead driver" rationale does not hold. LCSC C95939 shows "Part not found" on lcsc.com |

Claims that hold (rerun, not trusted): firmware tests 80 pass, 0 fail, 2 ignored. Three boards
at 0 ERC, 0 DRC, 0 airwires, with byte-identical BOM, CPL, netlist and board.json. Over-voltage
is fixed robustly. 22.8 ms and 35.4 ms reproduce. Caps 90 N and 40 N are in the code. RSP-750-12
62.5 A, 19.8 mF, 15.0/14.5 V chopper, 10 A fuse (C142683) and star ground are as described.

## Reruns

### Firmware tests (task 1)

`handkit/fw-core/Cargo.toml` has one feature, `std`. The integration tests need it
(`required-features`).

| Command | lib | tests/firmware.rs | tests/r5_loop.rs | Total |
|---|---|---|---|---|
| `cargo test -p handkit-fw-core -j 4 --no-fail-fast` | 52 pass, 0 fail | not built | not built | 52 / 0 / 0 |
| same with `--features std` | 52 pass | 20 pass | 8 pass, 0 fail, 2 ignored (`debug_trace`, `debug_hold`) | **80 / 0 / 2** |

The claim holds. Two of the passing tests were changed, not made to pass by the firmware alone
(finding 5, and `closure_time_against_rotor_inertia` asserts only up to 1.5 x J). Printed
values: full flexion 36.1 ms, last 40 deg 21.9 ms; J x 1.25 / 1.5 / 2.0: 24.1 / 26.0 / 31.8 ms
on the last 40 deg; stall steady 81.4 N, impact peak 137.9 N; hold 80.5 N over 1.2 s;
bus 10.91 to 14.91 V.

### PCB checks (task 2)

`handkit-md` writes into `docs/handkit/pcb/md` through `CARGO_MANIFEST_DIR`. To avoid writing
there, `handkit/pcb` was copied into a scratch workspace that points at the repo's `pcb`
engine crate. Then `cargo build --release -p handkit-pcb --bin handkit-md` and a run of all
three boards:

| Board | Routed | ERC | DRC | Airwires | Note |
|---|---|---|---|---|---|
| HK-MD-L | 72 / 72, 13 rip-ups, 69 vias | 0 | 0 | 0 | placement warning: "Y1 is 2.80 mm from the screw at (7, 23)" |
| HK-MD-P | 86 / 86, 23 rip-ups, 84 vias | 0 | 0 | 0 | |
| HK-ENC | 8 / 8, 4 vias | 0 | 0 | 0 | |

The JLCPCB BOM, CPL, grouped BOM, netlist and board.json are byte-identical to the published
files. `checks.json` differs only in `route_seconds`. The DRC cannot see the known GND joint on
HK-MD-P that changes layer without a via (README says so). It is joined only through the pours.

## 1. Blocking: the bus under-voltage margin collapses

Reproduced first: the repo's five-unit SIL (close all, then open all, `Bus::R5`) gives
10.91 to 14.91 V. Same code, same scenario, one parameter changed at a time. The driver keeps
its nominal parameters, as real firmware would before identification:

| Case | Bus min..max | Unit draw peak | PSU at its 62.5 A limit | Result |
|---|---|---|---|---|
| Nominal (repo test) | 10.91..14.91 V | 71.7 A | 2.3 ms | passes |
| Bus bar 2 mOhm instead of 0 (two-node model) | 10.69..14.66 V | | | passes |
| Rotor J x 1.05 | 9.60..14.60 V | 87.8 A | 4.1 ms | passes, 0.6 V left |
| Rotor J x 1.10 | 8.96 V | 95.1 A | 4.9 ms | **all 5 trip UnderVoltage** |
| J x 1.25 / 1.5 / 1.75 / 2.0 | 8.94 to 9.01 V | 89 to 94 A | 4.6 to 6.1 ms | **trip** |
| Supply path 50 mOhm (PSU + cable + diode) | 9.00 V | 64.5 A | | **trip** |
| Six units instead of five | 8.99 V | 94.6 A | 4.8 ms | **trip** |
| Bank halved (9.9 mF, cold or aged) | 10.13..15.01 V | 76.8 A | 2.4 ms | passes, chopper 0.43 J |
| LRS-350 (29 A) | 9.01 V | | 10.8 ms | trip |
| Cycloid eta 0.65 | 10.17..15.00 V | 81.9 A | 3.4 ms | passes |

Mechanism: during the acceleration each driver draws constant phase current, so its DC draw is
about constant power. When the five-unit demand (72 A at nominal) passes the 62.5 A supply,
the bank carries the gap. As the bus falls, the DC current rises, and the collapse feeds itself
down to `V_MIN = 9.0 V`. The fault latches (`State::Fault`) on every unit at once. In a catch,
that drops the ball. Rotor inertia is an estimate (`actuator.json`: "inertia ... estimates
to be measured"), and SPEC 4T randomises motor strength by +-20 %. A 10 % error is inside the
expected spread.

The SIL bus tests run the drivers without the hub, so the 55 A `SUPPLY_A` budget is not
exercised. The budget uses last cycle's `iq` (1 ms old, 2 ms with finding 3) against a 10 to
15 ms acceleration. It may save the case, but nothing shows it does. If it does, the
five-unit closure is slower than the single-unit 21.9 ms, and that time has not been measured.

Fixes, cheapest first: an under-voltage foldback in each driver (scale the phase current
limit from about 11 V down, instead of a hard trip at 9 V); a `V_MIN` near 7 V (DRV8300 GVDD
works from 5 V, and the 30 V FETs are fully on at 7 V); the hub in the SIL loop for this test;
a supply of 80 A or more or a bigger bank; then measure J at bring-up (`r5::ident`) before
claiming any of it.

## 2. Blocking: the driver bay breaks SPEC 4T, and integration was possible

SPEC 4T: "Controller: ... it must fit inside the forearm or elbow cap and run FOC current loops
at 10 kHz or more", and "One product: hand + forearm ... the elbow cap holding the single cable
gland". The R5 docs say the bay is "not part of the forearm". That is a SPEC change only the
owner can approve. None of the docs asks for that approval.

Was the elbow really impossible? The numbers below use the same forearm model as
`actuator.py` (95 x 75 mm to z = 88, 60 x 40 at the wrist, 2.5 mm wall, units from z = 20).

- Volume. Forearm interior is about 979 cm3. The ten units take 332 cm3. The eleven HK-MD
  stacks (30 x 12.5 mm) take 97 cm3, about 10 % of the interior.
- Existing stacks, unchanged. A greedy packing around the ten placed units (2 mm clearance)
  fits 6 stacks: 4 in one layer of the 20 mm elbow cap, 2 in the unit field. The cap section
  (about 90 x 70 inside) holds 4 discs per layer. Three layers at 15 mm pitch hold 12. So
  lengthening the elbow cap proximally by about 30 mm (cap 0 to 50 mm) houses all 11 stacks
  with no board change. The units do not move.
- Denser board, current cap. A 64 x 44 mm board fits the cap's cross-section (a 70 x 50 does
  not). A 4-layer double-sided board gives about 5,600 mm2 of placement. One axis (6 x
  PowerDI3333, DRV8300, 2 shunts, 2 INA181, passives) needs about 300 to 350 mm2. Each RP2354A
  with its LDO and crystal needs about 150 mm2. Two such boards carry 11 axes, at about 8 mm
  pitch each, inside the existing 20 mm cap. That costs a new board, not a new forearm.
- Heat. Six units holding at 12 A put about 6 x 1.6 W in the FETs and shunts, plus about 2 W
  of logic: about 12 W in the cap. That is on the path of the forearm fans, which are already
  mandatory. The bay moved 9.6 W out, not 45 W.
- Bus (two-node SIL: PSU + box bank, cable, cap bank, five units, chopper at the drivers):

| Layout | Driver bus min..max |
|---|---|
| Bay as built (19.8 mF at the drivers, 2 mOhm bar) | 10.69..14.66 V |
| Elbow: 19.8 mF in the cap, 10 AWG pair 1.2 m (8 mOhm) | 9.80..14.50 V |
| Elbow: 2 mF in the cap, 17.8 mF in the supply box, 10 AWG pair | 9.49..14.73 V |
| Elbow: 6.6 mF in the cap, 13.2 mF in the box, 12 AWG pair (12.5 mOhm) | trips at 8.99 V |

  An elbow layout with a 10 AWG pair is about 1 V worse than the bay. That costs less than the
  finding 1 problem the bay already has. Fix finding 1 and either layout works. A 19.8 mF bank
  is about 30 cm3 (6 x 16 x 25 mm). It fits the box, or the cap if the cap is lengthened.
- What the elbow layout removes: 1.2 m phase leads (25 mOhm each, doubling the 25 mOhm phase
  resistance, 5.4 W per unit at 12 A), 1.2 m SSI ribbons (finding 4), and the 33-conductor
  bundle (finding 7). Only a 12 V pair, e-stop and USB cross the gland.

Verdict: not impossible. The bay was a choice made under time pressure, and it trades a SPEC
requirement for less redesign. Keep the HK-MD stacks and put them in a 50 mm elbow cap, or
design a two-board cap driver.

## 3. High: RS-485 parser decodes at most half the setpoints

`handkit/fw-pico/src/bin/hk_md.rs`: the receiver hunts `A5 5A`, then collects exactly
`SETPOINTS_LEN` (160) bytes before checking TYPE and CRC. RE is tied to GND, so every driver
hears all eleven 22-byte STATUS frames, and they also start with `A5 5A`. A replay of that
parser over the cycle's byte stream (`SETPOINTS` then 11 x `STATUS`, random payloads):

- status replies always on the bus: 0.05 % of SETPOINTS frames decoded (the parser starts at
  the first STATUS, swallows 160 bytes, and eats the next broadcast's sync);
- replies only after a decode (the real feedback): 49.8 %, so every other cycle.

The 20 ms bus timeout does not fire, so nothing reports it. The effect: a 500 Hz control rate,
status every 2 ms, and the supply budget's lag doubled. Fix: check TYPE at byte 3 and set the
expected length from it (160 or 22), or reset on an inter-frame idle gap. The bus tests in
`fw-core` decode clean frames only, so add one with a mixed stream. Slot timing is also
loose. Replies are scheduled from when the polling loop saw the last byte, and that loop
stops during the tick (4 blocking ADC reads, a 16 us bit-banged SSI read, FOC). The 8 us guard
in the 45 us slot is less than that jitter. Use PIO or DMA, as the first review said.

At 6 Mbit/s the link itself is credible now that the bus lives inside the bay. The RP2350
divisor of 1.5625 is exact, the THVD1450 is rated 50 Mbit/s, and the runs are short. The
problems are in the firmware, not the wire.

## 4. High: 1.2 m encoder ribbon (MT6701 over SSI)

As built: bit-banged SSI at about 1.5 MHz (50 + 50 cycles at 150 MHz), 24-bit frame with
CRC-6, single-ended 3.3 V CMOS. Pin order 3V3, DO, GND, CLK, GND, CSN. The ribbon is 1.2 m,
in the same bundle as 33 phase leads that switch 12 V at up to about 1 to 2 V/ns, from 11
asynchronous bridges. At 1.5 MHz the timing is fine (6 ns per way against 333 ns per
half-bit). The failure modes are noise:

- Crosstalk. About 50 pF of wire-to-wire coupling over 1.2 m gives about 75 mA during a 1.5
  V/ns edge, enough to put volt-level glitches on a high-impedance far-end input. CSN is an
  outer conductor with no guard: a glitch restarts the frame. A CLK glitch adds a clock, so
  the bits slip.
- No termination. A 1.2 m line with a few-ns edge rings on CLK, so the MT6701 can clock twice.
  There is no series resistor at the RP2354A and no RC at HK-ENC.
- Common mode. Winding-to-frame capacitance (order of 100 pF) returns PWM edge current through
  whatever grounds the motor frame. If the HK-ENC screws or standoffs touch its ground, that
  current flows in the 28 AWG ribbon ground: about 1 uH times hundreds of mA per few ns is
  volts of ground bounce at the encoder.
- Read window. The read starts at the PWM counter top and lasts 16 us. Edges from its own
  bridge and the other ten fall inside it.
- Undetected errors. CRC-6 misses about 1 in 64 random corruptions. A frame that passes is
  used with no plausibility check.
- Coasting. On a CRC error `Tracker::update` coasts `pos`, but `mech_angle()` (the
  commutation angle) returns the stale `last`. At 777 rad/s a missed frame is 0.27 rad
  electrical, and the driver trips only after 20 in a row (5.4 rad, past reversal). A noisy
  link becomes torque loss and braking spikes before it becomes a fault.

Fixes: commutate on the coasted estimate, and add a slew check (reject a delta above
v_max x dt). Put RS-422 drivers on CLK and DO (one SN65C1167 class part per end), or ABZ via
differential drivers. At the least, add 33 to 47 ohm series resistors and a CLK filter, keep
HK-ENC isolated from the motor frame, and separate the ribbon from the phase leads. The
elbow layout of finding 2 cuts the run to about 0.2 m and removes most of this.

## 5. High: tendon impact peak above the cap

`stall_pull_reaches_60n_and_respects_the_cap` now asserts `peak <= cap + v sqrt(k m)` (225 N)
and `tail_max <= 1.05 x cap`. The measured impact peak is 137.9 N at 0.94 m/s, with the cap
at 90 N. The physics is right: a 1.43 kg reflected mass behind a 20 kN/m tendon cannot be
stopped by current. But this is no longer the "cap respected" claim. `actuator.json` moves the
burden to the mechanics: a "line of at least 560 N break". The R3 line (445 N knotted, about
50 % knot efficiency) gives about 1.6 on 137.9 N, below SPEC's factor 2. The line, the spool
pin and the stage need a 280 N rating, or the impact speed must come down (slow the last mm
before an expected contact).

## 6. Medium: HK-ENC geometry disagrees

| Item | `actuator.json` envelope | `docs/handkit/pcb/md/enc/board.json` |
|---|---|---|
| Board thickness | 0.8 mm | 1.6 mm (README: all three boards 1.6 mm) |
| Standoff | 2.0 mm | 3.5 mm |
| Magnet | 6 x 1.5 mm, sunk 0.75 mm | 6 x 2.5 mm, gap 1.0 to 2.0 mm |
| Name | HK-ENC | "HK-MD muscle driver (one per muscle unit, 11 per hand)" |

With the 1.6 mm board the stack is 39.1 + 5.1 = 44.2 mm, against a 44.0 mm envelope called a
"hard limit" with no spare slot. Order 0.8 mm boards for HK-ENC (and say so in the order
note), or re-run the packing at 44.5 mm. The HK-ENC also uses the motor's 16 x 16 M3 base
pattern, the same holes that usually mount the motor. The CAD must show where the motor's
mount is now.

## 7. Medium: cable through the elbow

Per unit: 3 x 18 AWG silicone (2.0 mm OD) + one 7.6 x 0.9 mm ribbon. For 11 units that is
33 x 3.14 mm2 + 11 x 6.8 mm2 = 179 mm2 of copper and insulation, 15.1 mm as a solid round.
As a real bundle (about 60 % fill) it is 19 to 20 mm, not the "about 14 mm" in `actuator.json`.
44 conductors in one gland, unshielded, carrying PWM. This adds 5.4 W of lead loss per unit
at 12 A outside the forearm, and the extra 25 mOhm per phase also costs voltage headroom at
speed. Shield the phase leads or twist them per unit if the bay stays.

## 8. Medium: supply margin rests on unmodelled behaviour

Even at nominal, the five-unit demand (71.7 A) exceeds the RSP-750-12 (62.5 A) for 2.3 ms,
and the bank carries it. Three things decide whether that is safe, and none was checked:

- the RSP-750's overload mode (constant current or hiccup) and its transient response. The
  model treats it as an ideal 10 mOhm source clamped at 62.5 A. A hiccup at 105 % would
  remove the supply mid-catch;
- the LM74700 ideal-diode FET under 70 A pulses (its SOA and drop are not in the model);
- the hub budget (finding 1). It is not in the loop.

## 9. Medium: local VM decoupling on HK-MD-P

Still C1, C2 (10 uF 1206) and C4 (10 uF 0805): about 18 uF effective at 12 V. The bank sits
at the bay's fuse block and reaches each stack through a fuse and an 18 AWG pair. At 20 kHz
each bridge draws pulses up to the phase current. With about 100 nH of pair inductance and
18 uF, the local node rings at about 120 kHz with Z0 about 0.075 ohm: about 2 V on a 30 A
step, undamped by ceramics. Add a 100 to 220 uF low-ESR polymer per stack, on the board or at
J1, and keep the pair short and twisted. The bus SIL has no wiring inductance, so it cannot
show this.

## 10. Low

- The chopper never switches in any case run, including the halved bank (0.43 J) and a
  driver whose VBUS sense reads a fixed 12 V (regeneration limit blind: 14.84 V max). The
  bank and the motor copper absorb the energy. Its stated purpose, "a driver that loses its
  firmware mid-brake", does not hold. A bridge that is off cannot regenerate below the bus:
  line back-EMF at 850 rad/s is 1.732 x 0.00297 x 850 = 4.4 V. Keep it as a cheap backup,
  and fix the rationale. The over-voltage finding of the first review is closed.
- LCSC C95939 (NTC) returns "Part not found" on lcsc.com today. JLCPCB's page lists it as
  Sunlord SDNT1005X103F3950FTF 0402 10k B3950, so the code is right. The "stock 110k" in
  `docs/handkit/bom/README.md` could not be reproduced. Keep a second NTC code.
- HK-MD-L: Y1 2.8 mm from a screw (placement warning).
- MT6701 MODE (pin 2) is still unconnected on HK-ENC (internal pull-up). The datasheet
  default was not confirmed (open since the first review).

## Recomputations (task 3)

Constants from `fw-core r5::UnitParams::FINGER`: Kt = 8.27 / 1855 = 4.458e-3 N m/A,
J = 2.3e-6 x 1.25 = 2.875e-6 kg m2, ratio 6, spool 8.5 mm (n = 705.9 /m), reflected mass
1.433 kg, finger 0.03 kg, i_peak 34 A.

- Regeneration: 0.5 x 2.875e-6 x 875^2 = 1.10 J per unit at full speed (matches the claimed
  1.103 J). Five units, all of it into 19.8 mF from 12 V: sqrt(144 + 2 x 5.5 / 0.0198) =
  26.5 V (matches 26.48). Bank headroom from 12 V to 14.5 V is only 0.66 J (0.80 J to 15 V).
  So the bus stays down only because the copper burns most of the energy: 1.5 x 30^2 x
  0.0566 ohm = 76 W of loss against about 114 W of mechanical power at 850 rad/s. The SIL
  confirms this: 5.41 J of regeneration over the cycle, a 14.91 V peak, 0 J in the chopper.
- Supply during a catch: SIL draw peak 71.7 A for five units (about 14.3 A each), 2.3 ms
  above 62.5 A. The margin is negative and the bank covers it (finding 1).
- Last 40 deg: free-motion acceleration about Kt i n / (m_refl + m_finger) =
  4.458e-3 x 34 x 705.9 / 1.463 = 73 m/s2. Rest to rest with bang-bang, 2 sqrt(0.00908 / 73)
  = 22.3 ms. Full flexion, 2 sqrt(0.022 / 73) = 34.7 ms. Model 22.8 / 35.4 ms, SIL 21.9 /
  36.1 ms (the voltage limit caps the speed at 777 rad/s). Claims reproduce.
- Sensitivity to J: t scales as sqrt(J). At 2 x J, (2 x 1.433 + 0.03) / 1.463 = 1.98, so
  22.3 x 1.41 = 31.4 ms, which fails the 30 ms target. The repo's SIL gives 31.8 ms when the
  driver knows J. With the driver at nominal parameters and the plant at 2 x J, I get 26.1 ms
  last 40 deg and 37.9 ms full. The controller is more robust than the repo's own test shows.
  The real J risk is the bus (finding 1), not the timing.
- Sensitivity to cycloid efficiency (plant eta, driver at 0.85): last 40 deg 21.9 / 22.9 /
  24.2 / 25.3 ms at eta 0.85 / 0.75 / 0.65 / 0.55. Full flexion is unchanged at about 36 ms,
  because eta only scales the load path in free motion. Force is where eta matters: the peak
  tendon force is 107 N x eta at 34 A, so 64 N at 0.6 and 59 N at 0.55, under the 60 N
  target. The 40 N hold cap gives about 4.8 to 5.6 N at the fingertip (ratio 0.12 to 0.14
  from the first review), still under the 8 to 12 N target for a hold of at least 1 s.

## LCSC spot check (task 5)

Ten codes read on lcsc.com today (page text only):

| Code | Expected | lcsc.com | OK |
|---|---|---|---|
| C3003196 | MT6701CT-STD-R | MT6701CT-STD-R, NOVOSENSE, SOP-8 | yes |
| C2860896 | THVD1450DGKR | THVD1450DGKR, TI, VSSOP-8 | yes |
| C50430 | 12 MHz 10 pF 3225 | X322512MMB4SI, YXC, 12 MHz, 10 pF, SMD3225-4P | yes |
| C95939 | NTC 10k B3950 0402 | "Part not found" (JLCPCB: Sunlord SDNT1005X103F3950FTF) | code right, not on LCSC |
| C25765 | 20k 0402 | 0402WGF2002TCE, UNI-ROYAL, 20k 0402 | yes |
| C3036056 | DRV8300DPWR | DRV8300DPWR, TI, TSSOP-20 | yes |
| C142683 | 10 A ATO fuse | Littelfuse 0287010.PXCN, 10 A 32 V | yes |
| C307331 | 100 nF 50 V 0402 | CL05B104KB54PNC, 0402 50 V X7R | yes |
| C19666 | 4.7 uF 0603 | CL10A475KO8NNNC, 0603 16 V X5R (used on 3V3 and DVDD: fine) | yes |
| C25079 | 120R 0402 | 0402WGF1200TCE, 120 ohm 0402 | yes |

9 of 10 match. The 10th is the right part, not listed on LCSC today. The five wrong codes of
the first review are gone from the published JLCPCB files (C2894658, C2681427, C2867264,
C8678 and C25768 do not appear).

## Not verified here

Nothing was built or measured. Not read: the MT6701 and RSP-750 datasheets, the LM74700 SOA,
stock levels and prices. The CPU time of the HK-MD loop on the RP2354A (it decides finding 3's
slot jitter) is estimated, not measured. The bus simulations reuse the repo's plant (no wiring
inductance, no capacitor ESR, ideal PSU dynamics).
