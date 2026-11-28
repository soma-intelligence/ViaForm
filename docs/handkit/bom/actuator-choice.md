# R5 muscle unit: actuator choice

Decision (2026-11-27, electronics workstream, revised the same day after two independent
reviews, `docs/handkit/review/electronics.md` and `electronics-2.md`): every one of the 12
muscle units is (11 until the owner added TAB, the second motorised thumb axis, later on
2026-11-27; TAB is the same unit as the finger units)

- motor: **iFlight XING2 2207 1855KV** FPV outrunner (12N14P, 50 mOhm interphase, 31.6 g,
  29.08 mm x 32.6 mm with a 13.5 mm shaft, 5 mm titanium shaft, 16 x 16 M3 mount, 17.84 USD),
- stage: **6:1 single-stage printed cycloidal** (6 lobes, 7 steel ring pins, two discs at 180 deg,
  backdrivable), cam clamped on the prop shaft by the prop nut, inside the stage (no gap),
- spool: **8.5 mm radius** for the finger and thumb units, **6 mm** for WFX, WDV and PRO,
- encoder: **MT6701 14-bit** (LCSC C3003196, MT6701CT-STD-R) on **HK-ENC**, a 30 mm 0.8 mm
  disc on the motor base, under a 6 x 1.5 mm diametric magnet sunk 0.75 mm in the circlip
  recess (0.0037 deg at the spool),
- driver: the **HK-MD** stack (HK-MD-L + HK-MD-P), one per unit, **in the elbow cap** (3
  layers of 4, SPEC 4T; not on the unit since the first review), 34 A peak phase current, FOC
  at 20 kHz, three 18 AWG phase leads (at most 0.25 m) and one 6-way ribbon (at most 0.3 m)
  per unit (`docs/handkit/pcb/README.md`, `docs/handkit/pcb/power.md`, `actuator.json`
  `elbow_cap`).

Machine-readable numbers: `handkit/actuator.json` (written by `handkit/pcb/tools/actuator.py`;
rerun it after changing a constant, never edit the JSON by hand). Its `envelope.cad_notes`
list is what the CAD workstream must take.

## What R5 asks and what the unit gives

All times are rest to rest, time-optimal (bang-bang with the 12 V voltage limit, 34 A,
31 mOhm per phase with the short lead). Tendon excursion: FDP spans MCP (7 mm pulley) and PIP
(6 mm); DIP is passive. Full flexion (MCP 90, PIP 105 deg) = 22.0 mm, last 40 deg = 9.08 mm.

| Target (SPEC 4T) | Model | Firmware in the loop (SIL) | Margin |
|---|---|---|---|
| last 40 deg of closure <= 30 ms | 22.8 ms | 21.8 ms | 27 % |
| full flexion <= 80 ms | 35.4 ms | 36.0 ms | 2.2 x |
| flexor tendon peak >= 60 N | 90.9 N at 34 A (I2t 1.6 s), 32.1 N continuous at 12 A | 81 N steady stall pull (90 % of the 90 N cap) | 35 % |
| catch hold 8 to 12 N at the tip, at least 1 s | 10.8 to 12.6 N at the 90 N cap for 1.5 s, then 4.8 to 5.6 N | 80.5 N held from 0.2 s to 1.2 s | met for 1.5 s |
| wrist 300 deg/s | 300 deg/s in 11.5 ms with a 150 g ball, 14 mm wrist pulley; 1.8 N m peak | | large |
| 12 units in a 95 x 75 / 60 x 40 mm forearm | 10 units of 31 x 44 mm fit with 4 mm sheath gaps; OPP and TAB in the thenar (TAB placement: CAD to confirm) | | 0 spare |

## Changes after the review (2026-11-27)

| Finding | Fix | Numbers |
|---|---|---|
| 4 Fit: the two-disc driver made the unit 53 mm, 8 or 9 fit | Driver stack moved to the driver bay (to the elbow cap since review 2); HK-ENC (0.8 mm) stays on the unit; motor-to-stage gap removed; thinner magnet sunk in the base | Unit 43.65 mm, envelope 31 x 44. Greedy 3D packing with 4 mm sheath gaps: 10 fit (53 mm: 8, 46 mm: 9). OPP to the thenar (SPEC 4T allows it) |
| 13 Inertia: speed fails at 2 x the estimate | Sensitivity in the model and in the SIL; bring-up identification `fw-core r5::ident` (spin-up at 3 A, coast-down, friction cancels; SIL check within 5 %) | Last 40 deg at 1 / 1.25 / 1.5 / 2 x J: 22.8 / 25.4 / 27.8 / 32.0 ms (model), 21.8 / 24.0 / 26.5 / 33.3 ms (SIL). Passes to about 1.7 x. Above 1.6 x measured: 7.5 mm spool |
| 6 Fingertip force | Peak current 30 to 34 A (motor vendor peak 35.08 A), cap 90 N, hold cap after 1.5 s (was 0.5 s), catch hold default 80 N | 10.8 to 12.6 N at the tip for 1.5 s |
| 11 Wrist pulley 18 mm too big | 14 mm | 1.8 N m peak, 300 deg/s in 11.5 ms |
| 12 Encoder stack-up | Magnet 6 x 1.5 mm sunk 0.75 mm, 1.25 mm air gap, chip 1.75 mm, board 0.8 mm | 4.55 mm under the motor base (was 3.5 mm standoff, impossible) |
| 10 Sources | See below | |

Sheaths: the 4 mm gap between units is for 3.2 mm OD PTFE guide tubes (one per tendon) that
run through the forearm unit field; the 4 mm shift housing starts distally of the field. A
4.5 or 5 mm gap fits only 9 units.

## Why this motor: the closure is inertia-bound

At these speeds the time is set by the rotor inertia reflected to the tendon, J (N/r)^2: for a
2207 rotor (about 2.3e-6 kg m2, x 1.25 for the cam) at N/r = 706 /m that is 1.43 kg, against
about 30 g of finger. The time-optimal closure scales like sqrt(J / tau^2): torque per amp (low
KV) and current matter, frame size does not help, because a bigger bell adds inertia as fast as
torque. Candidates for 60 N or more of stall pull:

| Candidate | Peak current | Best last-40 deg | Verdict |
|---|---|---|---|
| iFlight XING2 2207 1855KV (chosen) | 34 A | 22.8 ms | fits, cheap |
| same | 8 A (DRV8316 class integrated driver) | 81 ms | integrated 8 A drivers are too weak |
| T-Motor MN2806 KV400 (645 mOhm, 46 g, 35 x 26 mm, 46.90 USD, store.tmotor.com) | 8 A | 28 ms | 35 mm: only 6 to 8 units fit; not on Amazon or DigiKey |
| iFlight XING 2806.5 1300KV (retailer numbers) | 16 A | 44 ms | bigger rotor, too slow |
| T-Motor MN2212 KV780 (retailer numbers) | 12 A | about 50 ms | long rotor |
| DFRobot FIT1034 2804 gimbal 220KV (dfrobot.com) | 1 A | no 60 N solution | windings too resistive |
| Feetech STS3215 (R2, R3) | | 88 ms for 30 deg | dropped by SPEC 4T |

## Sourcing: SPEC exception asked

SPEC 4T asks for Amazon, Micro Center, DigiKey, LCSC or JLCPCB. On 2026-11-27 the Amazon search
page answered 503 to the reader, Micro Center answered 403, and DigiKey lists no FPV outrunner
(no T-Motor, no iFlight, no 22xx class motor). No listed alternative with a published phase
resistance and a 29 to 31 mm bell exists in those shops as far as the reader could see. The
XING2 2207 is sold by iFlight's own store (ships to the US), GetFPV, RaceDayQuads, Pyrodrone
and RobotShop. Decision: keep it and ask the owner for the exception. If an Amazon listing of
the same motor is found by hand (iFlight runs an Amazon store), it is a drop-in.

The shaft is solid titanium. SPEC prefers a hollow shaft for wiring and the encoder: with the
encoder on the shaft's bottom end and the leads leaving the base, R5 does not need the bore.

## Why a 6:1 cycloid and an 8.5 mm spool

With the motor fixed, N/r is the only free knob: high enough for 60 N at the current limit,
low enough not to drown in reflected inertia. 706 /m gives 91 N and 23 ms; ratios 5 to 6 with
spools of 7 to 9 mm all land within 2 ms. 6:1 is the middle of SPEC's 5 to 8 range, fits a
31 mm ring with 3 mm dowel pins (pin circle 24 mm, eccentricity 0.9 mm), is backdrivable and
prints without fine teeth. The 8.5 mm spool turns 148 deg for a full flexion.

## Impact load on the tendon

A full-speed closure into a rigid object meets the object with about 0.94 m/s at the spool.
The rotor's momentum (1.43 kg reflected) on the series tendon gives a transient no motor
current can stop: it cannot be kept under the 90 N cap by the series elastic and the current
limit. The SIL peaks are 138.8 / 151.8 / 159.7 / 168.0 N at 1 / 1.25 / 1.5 / 2 x the
estimated rotor inertia, then 81 N steady (under the cap). The firmware drops its motion
profile at the impact so the PD brakes at once, and damps the rotor-tendon mode while
pressing.

Design load: **170 N** (`fw-core r5::F_IMPACT_DESIGN`, asserted by the stall test at every
inertia; the old 225 N "momentum bound" assertion is gone). The tendon line, its knots, the
spool pin, the stage and the anchor take 170 N with a factor of 2 (340 N): a line of at least
680 N break at a 50 % knot (the R3 0.5 mm 100 lb line, 445 N, is not enough). FEA input:
`docs/handkit/fea/load_cases-input.json`; CAD note in `actuator.json`.

## Supply

See `docs/handkit/pcb/power.md`: RSP-750-12 (62.5 A) in a box behind an ideal diode, one
10 AWG pair to the elbow cap, 19.8 mF bank and brake chopper in the cap, under-voltage
foldback from 10 V to 8 V and ride-through under 7 V in every driver, firmware regeneration
limit from 14.5 V, hub budget 55 A, one 10 A fuse per unit. SIL: five units closing and opening
together keep the bus between 10.78 and 15.01 V; with 2 x J, six units and a 50 mOhm supply
path together, 9.33 V minimum, no unit stops driving.

## Verified and not verified

Verified on the vendor page (2026-11-27): XING2 2207 1855KV: KV, 12N14P, 50 mOhm, 31.6 g with
wire, 29.08 x 32.6 mm, 13.5 mm shaft, 5 mm titanium shaft, 9 x 4 x 4 bearings, 16 x 16 M3,
35.08 A peak, 841.9 W, 17.84 USD (shop.iflight.com). MN2806 KV400 and DFRobot FIT1034 numbers.
Every LCSC code of HK-MD and HK-ENC (second pass, `docs/handkit/bom/README.md`).

Not verified:

- the motor in a SPEC shop (see Sourcing);
- the rotor inertia (estimate, measured at bring-up with `r5::ident`) and Kt (from KV);
- Kt at 34 A: iron saturation may cost 5 to 10 % of torque (pull still about 82 N);
- the cycloid efficiency (0.85) and its lost motion; the tendon stiffness (20 kN/m);
- the magnet field at 1.25 mm with a 6 x 1.5 mm magnet, and the circlip recess depth;
- the thermal numbers (10 K/W enclosed, 14 J/K);
- the 31 x 44 mm packing and the 2 x 2 driver layers of the elbow cap are feasibility
  checks, not the CAD layout.
