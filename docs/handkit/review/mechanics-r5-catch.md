# HandKit R5 mechanics: catch pass review (2026-11-27)

Written by the mechanics workstream (handkit/cad, handkit/sim). Status of the R5 catch pass:
what changed in the CAD, what the checks and the sim say, and what stays open. Nothing here
is frozen; `docs/handkit/cad/FROZEN` is not written (see "Why not frozen").

## Tendon impact peak

The firmware SIL (handkit/fw-core/tests/r5_loop.rs, docs/handkit/fea/load_cases-input.json,
case R5-tendon-impact) measures 139 to 168 N on a flexor when a finger closing at full speed
(0.94 m/s at the spool) hits a rigid object, against the 90 N current cap. The cap cannot act
inside the 3 ms transient: the reflected rotor mass (1.43 kg) carries the momentum.

Energy balance on the CAD tendon path (rotor kinetic energy into the tendon chain, plant as
in the SIL: tendon 20 kN/m in series with the 50 kN/m contact, plus the CAD series elastic
spring, 5 N preload, 5.7 N/mm, solid at 74 N):

| rotor inertia | energy (J) | peak, SIL plant without the spring (N) | peak with the CAD spring (N) |
|---|---|---|---|
| x1 | 0.63 | 138.8 | 72 |
| x1.25 | 0.79 | 151.8 | 94 |
| x1.5 | 0.95 | 159.7 | 116 |
| x2 | 1.26 | 168.0 | 150 |

So the series elastic spring the CAD already carries (FDP x 4 and FPL) halves the nominal
peak, but it goes solid at 74 N and the peak climbs again above x1.25 inertia. The SIL plant
does not model the spring; the sim uses 8 N/mm, the CAD 5.7 N/mm. Request to fw-core and sim:
use one series elastic law (the CAD's) in both plants.

Decision taken in the CAD (handkit/cad/src/model.rs, written to handkit/spec.json `tendon`):

- Tendon: UHMWPE 12-strand braid 0.7 mm, 200 lb class, line break at least 890 N (was 0.5 mm,
  100 lb, 445 N). The 1 mm bore PTFE liners take it.
- Terminations: spliced eye or three or more turns round a 3 mm pin, about 85 % efficiency,
  756 N at the weakest point; no bare knots (about 55 %, 490 N, under the 680 N ask).
- Design impact load stays 170 N (fw-core F_IMPACT_DESIGN), so the tendon is at SF 4.4 at its
  termination.

Open: the spring at 74 N solid sees about 1.4 GPa shear (8 F D / pi d^3 x Wahl 1.25), at or
over the allowable for preset music wire. A spring that stays elastic to 100 N at about 4.5 N/mm
needs about 1.6 mm wire, 12.6 mm OD, 44 mm free length per flexor, which does not fit the
current bank row (7 mm OD, 20 mm). Not changed in this pass.

## CAD changes in this pass

- Forearm row B muscle bank repacked (`layout.rs` SLOT_B, rows A and C unchanged), station
  125 of the skin profile 93 x 74: forearm_sections passes (130 mm station 93.6 x 74.6 mm
  against 90 x 70, limits 6 % and 8 %).
- FPL lead runs 1 mm further in at its bank corner (was 0.35 mm into the sleeve); the other
  leads keep r 33.5 mm, clear of the wrist idler bearings.
- Palm ball seat (`parts.rs` SEAT, `palm_pad_region`): 12 mm TPU 85A cushion, conical seat
  radius 30 mm, slope 12 deg, 5 mm apex rounding (5.3 mm deep), flush rim blended 3 mm, a
  heel lip 3 mm proud at the wrist crease. Geometry for the sim in
  `docs/handkit/cad/palm_seat.json`. All pads TPU 85A.
- Palm pad clearances: thenar sweep 2 mm proud (TPU on TPU at most 2.5 mm at full CMC
  flexion), wrist sweep 2 mm over a 20 x 9 flexion x deviation grid (was 14 x 6).
- Ball check: the ball lands with the thumb at its reposition limit (the catch pre-shape);
  seat sub-checks: first contact in 3 of 4 quadrants for 40 and 67 mm balls (100 mm
  reported), heel lip rise at least 3 mm for a 67 mm ball rolling to the wrist.
- Tendon spec (above), STEP at most 2,500 triangles per part.

## Checks (docs/handkit/cad/checks.json)

Before: ball_contact and forearm_sections red. After: only ball_contact red. counts 40
printed parts (limit 40), 29 screws (limit 40), 0 glue; static interference, ROM (88
poses), opposition, tendons, pins, DFM bed, mesh health green.

ball_contact detail: seat 3/3/1 quadrants (40/67/100 mm), heel lip rise 11.7 mm: the seat
works. The wrap fails: best ball centre (-30, -48.8, 90) mm, index tip 21 mm short, ring
proximal 9.7 mm inside the ball. Cause: the thumb points palmar at every CMC angle, so the
ball cannot reach the seat; see GAPS (CAD, R5 catch pass). A thumb placement beside the palm
was searched (FK replica with opposition, reposition and ball wrap terms, 16 runs) and
rejected: it wraps the ball but loses pad facing for the index and middle (-0.45 against
-0.6). Fix needs a second actuated thumb axis or a rotated thumb pulp.

## Sim (handkit/sim/py/hk5, held-out seeds from 1e9, never used for choices)

| run | palm | policy | throws | rate | bounce | miss | drop |
|---|---|---|---|---|---|---|---|
| r5main (before) | placeholder | r5b | 5000 | 13.6 % | 3706 | 452 | 157 |
| r5seat_r5b | CAD seat | r5b | 2000 | 2.5 % | 1822 | 102 | 24 |
| r5seat_r5s | CAD seat | r5s (CEM 8 x 24 x 32 from r5e, training seeds) | 2000 | 2.55 % | 1796 | 128 | 24 |

Training-seed diagnostics (seeds 6e7, 600 throws, policy r5b): placeholder palm on the new
assembly 13.3 %; CAD seat with pad E 0.6, 3 or 8 MPa 2.0 to 2.3 %; one flat seat box 2.3 %;
no rim strips 5.3 %; rounded capsule rim 4.8 %; steeper cone 20 deg 6.7 %. So the seat
modulus and the multi-box seat are not the cause; the placeholder's proud thenar and
hypothenar ellipsoids hold the ball better than a shallow seat with a flush rim. Honest
held-out catch rate on the current CAD: 2.5 %, down from 13.6 % on the placeholder palm.
Bounces stay the dominant failure (90 %). Next step: proud rounded eminences round the seat
(at least 6 mm above the apex on the radial and ulnar sides) in the CAD, then retrain.

## viaform-report items (coordinator)

1. Interference 19 mm: the report counts intended fits (set screws in actuator envelopes,
   inserts, pressed pins, tendons in channels, the flexible wrist skin over the carpus,
   18.9 mm). The CAD check passes at 0.3 mm with those pairs declared by design. Open in the
   report tool (not edited here).
2. ROM, 19 joints short of limits: the report poses tendons as rigid bodies. The CAD ROM
   check (every joint at both limits, home, grasp, 48 random poses) passes.
3. DFM 13 parts: not changed (thin walls on the spools, palm, palm pad, little middle). Open.
4. FEA SF under 2 at 170 N: not rerun (docs/handkit/fea is not ours). The tendon now holds
   756 N at its termination; the series elastic brings the nominal peak to 72 N; part
   thickening not done. Open.
5. Pronation: assembly.json has it as `forearm_pro` (elbow to radius, -80..+80 deg).
6. STEP 282 MB to 115 MB.
7. Episodes not re-recorded: the catch rate on the final CAD is too low to film, and the
   contact truth check needs the CAD meshes in the sim. Open.
8. Look (taper, hidden tendons, no seam band, cap blend): not done. Elbow cap stays option A
   (85 mm, actuator.json elbow_cap) per the electronics update.

## Why not frozen

ball_contact is red, the held-out catch rate fell to 2.5 %, and items 3, 4, 7 and 8 above are
open. `docs/handkit/cad/FROZEN` is not written. Current assembly.json sha256:
0ef5c195b7d9c4447511a7d4f14257d8dd077edec98746d49155987a4610ac1c (2026-11-27).
