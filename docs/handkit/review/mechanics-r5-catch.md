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

## Twelve-unit pass (TAB, cap option A), 2026-11-27

Owner decisions: a second motorised thumb axis (unit 12, TAB, CMC abduction), 12 muscle
units, elbow cap option A (12 stacked HK-MD driver discs, docs/handkit/pcb/cap-envelope.md).

CAD changes:

- Thumb as an offset Cardan: palm, then `thumb_cmc` (abduction pin along the palm y axis,
  16 mm proximal of the old CMC, -65 to 20 deg), then `thumb_metacarpal` (flexion pin 16 mm
  further, -15 to 60 deg). New printed part `thumb_trapezium` (PETG) on the abduction link.
  The PRO coupler merged into the frame hub (clamp spline and one M3) and the transverse
  metacarpal ligament became a bought silicone cord, so the count stays 40 printed parts
  (32 designs), 31 screws, 0 glue.
- TAB unit in the forearm bank, row C dorsal centre (layout.rs slot 6), looped on a 7 mm drum
  at the abduction pin; abductor and adductor strands on lanes 2 and 3. The skin profile rises
  to y 52 between 60 and 100 mm from the wrist for it (forearm_sections still passes: 96 x 76,
  93.6 x 73.6, 60.3 x 40.2 mm against 95 x 75, 90 x 70, 60 x 40).
- Elbow cap from cap-envelope.md: 100 mm long (95 inside), 95 x 75 oval, 4 layers of 3 stacks
  at 15 mm pitch; model.rs now reads `odd_layers_mirrored_in_x` (CapSpec.mirror_odd) and
  `stacks`, and mirrors layers 2 and 4 in x. bought.rs writes 12 fuses (from the stack count).
- Palm seat: seat centre moved ulnar to (-19, 50) mm (ulnar of the thumb's sweep), radius 22,
  slope 14 deg; rounded thenar and hypothenar eminences 6 mm proud of the rim, 34 mm from the
  seat centre on the heel (palm_seat.json `eminences`); the cushion is cut and filled to the rim
  plane within 34 mm of the seat axis, so the cone is level all round. That cut first spanned
  only 1 mm below the rim and left a floating 6 mm TPU island under the heel side, which is why
  a 67 mm ball met the seat on only two quadrants in earlier runs (fixed).
- Series elastic flexor spring: 1.1 mm music wire, 7.8 mm OD, 8.5 coils, 25 mm free, 5.7 N/mm,
  12 mm travel to solid (about 68 N), about 1.19 GPa shear at solid (0.56 of Sut, elastic only
  if preset; fatigue not covered).
- Ball check: the wrap search covers the thumb's abduction with free MCP and IP, a squeeze
  window per digit (nominal 1.5 mm, plus or minus 0.8 mm, inside the 1 mm rule) and a weight
  on rigid parts sinking into the ball.
- Export: parts/ and plates/ are built in a temporary folder and swapped in by rename, and every
  file is written beside its target and renamed over it, so a reader (the FEA run) never sees a
  half-written or missing folder.

Checks (docs/handkit/cad/checks.json, full resolution): every check green. ball_contact: seat
first contact in 4 of 4 quadrants for 40 and 67 mm balls (100 mm: 1, reported), heel lip rise
12.3 mm, ball centre (-10, -55.4, 70) mm, every tip pad at the ball, rigid at most 0.31 mm
inside (little_distal), pads squeezed at most 2.68 mm, thumb at CMC abduction 5.8 deg and
flexion -13.8 deg. Opposition pad dots: index -0.65, middle -0.62, ring -0.72, little -0.61.
ROM 88 poses, static interference, tendons, pins, DFM bed, mesh health, counts green.

Cap lead fill (cap-envelope.md asks): layers 2 to 4 send 9 units of leads (3 x 18 AWG silicone,
about 1.9 mm OD, plus a 6-way 1.27 mm ribbon: about 15.4 mm2 per unit) through the four 12 mm
channels; with the layer 1 12 V pairs and the RS-485 ribbon the busiest section carries about
163 mm2, 36 % of 452 mm2 (a channel with three units about 46 %). It fits on area; the
crescents beside the single stacks are the spare room for ribbons.

Cap air: the CAD keeps its own air path (two 25 mm fans at the cap lip, intake through the cap
grilles, most air out of the dorsal Voronoi of the sleeve, a share down over the driver layers
and out at the end plate). cap-envelope.md describes 40 mm forearm fans pushing into the cap and
out of the end plate vent. The skin keeps the Voronoi and the grilles open, but at 28.5 W
average and 79 W peak in the cap the share of air that crosses the driver layers is not
computed (GAPS, CAD).

### Spring law for the firmware and the sim

One law for the flexors (FDP x 4, FPL), at the spool, tendon pulled in positive:

- F = 0 below the 5 N preload stroke; then F = 5 + k_s s for the spring stroke s from 0 to
  12 mm, with k_s = 5.7 N/mm, in series with the 0.7 mm UHMWPE line (about 80 N/mm over
  0.3 m): k = 1 / (1/5.7 + 1/80) = 5.3 N/mm, up to about 68 N.
- Past 68 N the spring is solid and only the line is left: k about 80 N/mm.
- Extensors (EDC hood): 2 N/mm take-up spring, no solid stop in the useful range. Wrist, OPP,
  TAB and PRO loops: line only.

Today fw-core `r5::muscle::TENDON_K` and the SIL plant use 20 N/mm for every unit (no series
spring), and hk5 uses 5.7 N/mm linear without the solid stop (params.py `k_se_flexor`, GAPS
SIM). Request to fw-core (not edited here): a piecewise flexor law as above, with the solid
point at 68 N, in the momentum observer's plant and the SIL plant; to the sim: the solid stop
as a second, stiff tendon range. With the spring the nominal tendon impact peak stays near 72 N
(section "Tendon impact peak"), so the design load stays 170 N.

### Sim (held-out seeds from 1e9, never used for choices)

CEM r5t: 8 iterations x 24 candidates x 32 training throws (seeds under 1e8), from r5s, with
the two TAB parameters (tab_pre_deg, tab_close_deg) added. Training means stayed at 0.1 to
3.6 % across iterations, no climb.

| run | palm | policy | throws | rate | bounce | miss | drop | penetration |
|---|---|---|---|---|---|---|---|---|
| r5t_eval | CAD seat + eminences, 12 units | r5t | 2000 | 1.3 % | 1857 | 79 | 37 | 1 |

By ball (held-out): diameter 30 to 50 mm 5.2 %, 50 to 70 mm 1.4 %, 70 to 90 mm 0.1 %, over 90
mm 0 %; speed under 3 m/s 2.9 %, over 8 m/s 0.4 %; ball restitution 0.3 to 0.5 2.4 %, 0.7 to
0.9 0.5 %. Bounces are 93 % of the throws: the ball leaves the hand before the fingers close,
which is a controller and contact damping problem as much as a seat problem. The held-out rate
is lower than the placeholder palm's 13.6 % and is not worth filming, so the episodes were not
re-recorded.

Training-seed diagnostic (seeds 6e7 to 6e7 + 599, policy r5t, 12-unit hand): CAD seat with
eminences 1.5 % (561 bounces), placeholder cupped palm (HK5_NO_SEAT) 7.0 % (487 bounces). The
CAD seat in hk5 is still a set of boxes, a cylinder and two ellipsoids standing in for the
cushion, so the gap is between that stand-in and the placeholder, not proven to be the real
pad; loading the palm_pad mesh as the sim's contact geometry is the next step. hk5 tables are
now keyed by the model text (seat.py `seat_table_<hash>.npz`), so a CAD change rebuilds them.

### FEA (docs/handkit/fea/cad_requests.md, read only)

30 of 32 parts under SF 2 in some case, 23 in a primary case (worst forearm_frame and
little_middle 0.10, elbow_cap 0.17, proximal phalanges 0.24 to 0.28, carpus, palm and
thumb_metacarpal 0.31). Not addressed in this pass: the fixes are local solid regions and wall
thickening at about 25 sites, and an SF of 0.10 needs about 20 times less stress at the peak,
which wall changes alone will not give without new FEA runs to check them. The requests also
predate the TAB and seat changes, so they must be rerun on this export first.

## Why not frozen

Every CAD check is green (full resolution, 2026-11-27), but FROZEN needs every check of the
plan to pass and it does not: the held-out catch rate is 1.3 %, the FEA requests (23 parts
with a primary case under SF 2) are not fixed, the report's 13 DFM items and the look items
(taper, continuous skin, seam band, cap blend) are not done, and the episodes are not
re-recorded. `docs/handkit/cad/FROZEN` is not written. Current assembly.json sha256:
53b210eb4f5bcf3110001a3be2ff3554d807e7164b2c6de15fcb5340c77525d2 (2026-11-27).
