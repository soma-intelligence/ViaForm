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
- Series elastic flexor spring (superseded after the split, see below): 1.1 mm music wire,
  7.8 mm OD, 8.5 coils, 25 mm free, 5.7 N/mm, 12 mm travel to solid (about 68 N), about 1.19 GPa
  shear at solid (0.56 of Sut, elastic only if preset; fatigue not covered).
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

Re-sized after the split (2026-11-27, see "CAD pass after the split" below). One law for the
flexors (FDP x 4, FPL), at the spool, tendon pulled in positive:

- F = 0 below the 5 N preload stroke; then F = 5 + k_s s for the spring stroke s from 0 to
  5.5 mm, with k_s = 12.5 N/mm, in series with the 0.7 mm UHMWPE line (about 80 N/mm over
  0.3 m): k = 1 / (1/12.5 + 1/80) = 10.8 N/mm, up to 74 N.
- At 74 N a stop on the PTFE sleeve meets the spring seat (1 mm before coil bind); past it only
  the line is left: k about 80 N/mm.
- Extensors (EDC hood): 2 N/mm take-up spring, no solid stop in the useful range. Wrist, OPP,
  TAB and PRO loops: line only.

The same numbers are in handkit/spec.json `series_elastic` (k_n_per_mm, preload_n,
travel_to_stop_mm, stop_n, law). fw-core `r5::muscle::TENDON_K` and the SIL plant use 20 N/mm
for every unit; the sim agent owns hk5 and the fw-core law from the split on. With this
stiffer spring the nominal tendon impact peak is about 131 N (139 N with no spring), not 72 N:
the 72 N figure needed the 5.7 N/mm spring, which would have yielded at solid.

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

## CAD pass after the split (2026-11-27)

The sim agent owns handkit/sim and the fw-core spring law from here; this pass touched
handkit/cad and docs/handkit/{cad,assembly} only.

- Palm wrist tongue: the palm's cut by the carpus over wrist deviation used the raw carpus
  (no clevis slot) and removed the whole tongue round the dev pin, so every earlier R5 palm hung
  on nothing at the wrist (FEA: "no bore found there"). The tongue now stays, GAP inside the
  slot walls; FEA finds the bore.
- EDC central slip pin: moved from (0, 6, 3.5) over the proximal's sweep to (0, 5.6, 7.0) in a
  dorsal tubercle, 10 mm pin (layout::CENTRAL_SLIP; the tendon site moves with it). FEA EDC on
  the final export: little_middle 0.11 to 4.51; palm tab_adductor 0 to 0.41; elbow cap inserts
  0.18 to 1.99 (M6) and 2.8 to 3.0 (M3).
- EPL now crosses the dorsal carpal rod at x 8.4 (at x 10.5 it ran through the radial ear).
- Elbow cap: plate screw bosses 11 mm across, blended; a 14 mm boss round the M6 loading insert.
- DFM: parts can be opened by a 0.4 mm ball on the surfacing grid (mesh.rs), which removes the
  slivers under 0.8 mm left between joint sweeps; on for the palm, palm pad and middles. By the
  report's ray rule (1300 to 1500 samples): palm 1.1 % under 0.4 mm, palm pad 1.5 %,
  little_middle 0.1 %, spools 0.1 to 0.3 % (all under the 2 % fail line; spools still warn at
  5 to 6 % under 0.8 mm, the spline teeth). The dorsal hood bulge was removed (it made it worse).
- Spring: re-sized (section "Spring law" above): 1.4 mm peened music wire, 12.5 N/mm, stop at
  74 N 1 mm before bind, 600 MPa there, fatigue safety factor 1.5.
- Not fixed: TAB channel ends sit inside the thumb metacarpal's swept volume, so the palm
  cannot hold them (FEA palm tab_adductor SF 0); needs a redirect pin or rib outside the sweep.
  The forearm look items: the row C hump comes from three 31 mm units there, and no layout of
  three such units in row C is a human section (GAPS, CAD).
- FEA reading: several primary tendon cases hold the part on one pin only, and displacements of
  10 to 20 mm under a single tendon (forearm_frame, palm) show the part turning about that
  support; those SF values do not judge the walls. Reported to FEA in GAPS, not edited.

Every CAD check is green at full resolution on this export.

## TAB redirect and look pass (2026-11-27, after Quentin's motor decision)

- Motor toward the elbow: not built. Row A sits against the cap lip and the seam, the springs
  and the tunnel fill the space distal of the bank, and a fifth unit in the row A or row B
  diamond makes a pentagon about 95 mm deep. Options for a decision: forearm +52 mm (TAB
  tendon about +156 mm, 155 to about 311 mm, stiffness about half), TAB in the thenar, smaller
  row C units, or TAB in the cap with a Bowden. The row C hump stays.
- TAB adductor: a 3 x 6 mm redirect pin outside the thumb metacarpal sweep, in a palm rib
  (site tab_redirect, palm link (17.9, 4.0, 13.1)). Wrap 61 deg at home, length 155.3 mm
  (home) and 156.5 mm (power grasp). FEA at the new 139 N: 0.35 home, governed at the wrist
  tongue (one-pin support), not at the pin.
- Look: the forearm rounds off to a 92 mm circle at the cap lip and the cap lip is the same
  circle, so the seam is flush (0.6 mm running gap). The cap still blends to its 100 mm bay;
  Voronoi and vents unchanged.

## Row D, palm pad on the mesh, phalanx pads (2026-11-27, export 513c681e)

- Forearm 317 mm (Quentin's decision, +52): row D one unit pitch proximal of row A (base hand
  z -263), TAB on its dorsal slot; the elbow cap, PRO, seam, race, roof, bay, fans and leads
  moved 52 mm toward the elbow. Row C holds FPL and OPP only, so the distal section is 72 x 58
  at s 60 and 86 x 70 at s 100 (the TAB hump is gone). The frame (280 mm) and the sleeve
  (260 mm) split at hand z -215 for the 256 mm bed: 40 printed parts of 40.
- TAB for the sim: abductor 294.6 / 296.3 mm (home / grasp, was 133.7 / 135.3), adductor
  312.7 / 313.9 (was 155.3 / 156.5); strand stiffness 0.45 x and 0.50 x of the row C values;
  about 90 deg over the row D idler, redirect pin 61 deg at home unchanged.
- Palm pad (sim items 9 to 12 and 15): seat at palm (-26, 52), hypothenar (-37, 26) and thenar
  (-4, 31) eminences, heel lip x -30..-3. On the exported palm_pad.stl: cone within 0.49 mm,
  eminence and lip tops within 0.4 mm of palm_seat.json; hk5.meshcheck (run on a scratch copy,
  docs/handkit/sim untouched) rests the 40 / 67 / 100 mm balls 0.15 / 0.19 / 1.32 mm from the
  seat axis. Item 13 (wrap 20 mm distal of the seat) is not met: distal of palm z 61 the
  proximal phalanges sweep the pad.
- Why the old ball_contact passed: it sampled points of the SDF mesh with weak rules (3 of 4
  quadrants, heel rise on one line), never the cone, the eminences, the lip or a resting ball.
  It now ray casts the meshes with the sim's rules, and the export re-reads the written
  palm_pad.stl and palm.stl and stops (docs untouched) if they disagree with checks.json.
- Item 14: 4.2 mm TPU 85A pads on the proximal and middle phalanges and the thumb proximal
  (9 parts); the flexor PTFE tube runs through the pad over its span.
- Finger spool travel 4.0 rad = 34 mm: covers home to power grasp (2.3 to 3.7 rad), not the
  full ROM (FDP 5.4 to 6.1 rad, EPL 6.5); the spool groove allows 10 rad.

## Structure pass, pins flush, render data (2026-11-28, export 8e8f9e73)

- Frame idlers (FEA SF 0.09 at the fdp_middle seat): every idler seat has a 2.4 mm radial tie
  and a 2.4 mm strut out and toward the elbow, under the arriving tendon (was one 1.8 mm tie).
- Frame joint (FEA SF 0.25, set screws in a 1.6 mm liner): a bolted flange at hand z -215,
  7 mm rings on each side, four 7.2 mm bosses at 35 / 145 / 215 / 325 deg, four M3x10 axial
  from the elbow piece into tapped distal bosses. The radial set screws are gone; the spigot
  stays for alignment. Screws 35 of 40.
- Elbow cap (FEA SF 0.13 at screw_elbow_cap_1): the PRO mount is a 6.4 mm plug down to the
  spider with a clearance hole and a head counterbore (the screw had no hole before), end
  plate bosses 12.4 mm across, M6 plug boss 16 mm.
- Index and middle proximal (FEA SF 0.24 at the EDC hood arc): the palmar pad starts 3 mm
  further from the MCP and stops at y -3.5, and a 3 mm extensor hood ridge runs over the EDC
  liner (it sat 0.4 to 0.8 mm under the dorsal surface) on the index, middle and ring
  proximals; not on the little, where the sweep cuts the palm's little tongue loose.
- FEA spot checks on this export (current viaform-fea, outside docs/handkit/fea): EDC hood
  arc index 0.22 to 0.56, middle 0.32 to 0.83, ring 0.73; elbow cap screw_elbow_cap_1 0.13 to
  0.17, M6 insert 1.43 to 2.21, drop 0.09 to 0.15; flange screws 0.27 to 0.44 (the set screws
  were 0.25 / 0.30). Every M3 preload case in the FEA set sits near 0.4 (median 0.435 over 24
  cases), so the preload model, not one boss, governs them. The 150 g ball on the index
  proximal is 0.47 (0.92 on 513c681e): the pad recess moved 3 mm distal.
- Pins (render and sim request: heads 0.9 to 2.2 mm proud under the ball): anchor, DIP, PIP,
  slip anchor, thumb IP and FPL anchor pins are trimmed so both ends sit 0.4 mm under the
  outer surface of the parts on their link, pads included.
- Render data in assembly.json: intended_fits (522 pairs: screw in its hole and thread, pin in
  its bores, insert in its boss, leads bundled, spool on its unit), muscle_units (12, PRO on
  forearm_pro) and tendon polylines for home, power_grasp, catch_open and flex_max.
- Not done: thumb rest pose (CAD home is the kinematic zero; catch_open puts the thumb beside
  the palm), the low band under the rim (it is the thumb flexion path), tendon-site walls on
  thumb_metacarpal, carpus, thumb_trapezium and palm, the 6 DFM thin walls, the forearm look
  items and a palm cover (a 41st printed part).

## Wrist tunnel at the axis, thumb paths (2026-11-28, export 372461ad)

- Sim item 16 (the grip collapsed the wrist): the carpal tunnel now runs over the wrist
  flexion axis. One 3 x 43 mm steel rod replaces the two flexion pins; the FDP x 4 and the
  FPL cross the wrist on its dorsal side, so their moment arm about wrist_flex is the rod
  radius, 1.5 mm, from -50 to +70 deg at the grasp (was 11 at home, 12.8 at the grasp, 20 at
  70 deg); past -50 deg of extension they lift off the rod (3.0 mm at -60). The palm tunnel
  exit moved from y -11 to -7 to keep the bend there small. The grip now puts at most about 0.6 N m on the wrist; WFX gives 1.87 N m in
  extension (128.8 N on 14.5 mm). tendons.json `wrist` lists every flexor and extensor arm at
  the four named poses, over the wrist range and with deviation, and the WFX capacity. No new
  part, no new motor; the carpal floor rod is gone.
- Sim item 17: CMC flexion stops at 47 deg; the palm pad clears the thumb's closing paths
  from every rest abduction (-65 to +3 at flexion -15) to abduction +20 at flexion 45 and fills
  the low band outside them (0 to 8 mm under the rim, was 6 to 10). The thenar eminence
  moved to palm (-15, 20), out of those paths; the heel lip spans x -30 to -21.
- Sim item 18: no radius changed (the FEA site patch does not depend on it); the carpus wrap
  brings FDP and FPL to the axis.

## Flexion rod, carpus walls, frame, FEA load model (2026-11-28, export e689dfa2)

- Flexion rod: 4 x 43 mm hardened ground steel (was 3 mm). The FEA cannot load a bought rod,
  so by hand: 380 N at mid span of the 20 mm bare tunnel gives 302 MPa (point load, 151 MPa
  spread) and 0.03 mm deflection; 3 mm was 717 MPa. Carpus wall bearing about 13 MPa, fork
  8 MPa. The flexor wrist arm is the rod radius, 2.0 mm (was 1.5).
- Carpus: top and dorsal rod at y 18.5 (5.2 mm over the clevis slot, was 2.9), 1.5 mm of ear
  over the dorsal rod bore (was 0.5), WFX extensor anchored at x -9 beside the ear (was -4,
  mid span), dev pin 15 mm. Spot FEA: EPL 0.31 to 0.50, wfx_extensor 0.48 to 0.76, wrist_dev
  bearing along 1.14 to 1.63. Still under 2: the wfx and dev peaks sit on the 1.5 mm patch
  of the WFX anchor (its load, and its hold in the dev cases), see below.
- Frame: the carpus clearance sweep was built in the radius link frame and cut from the frame
  in the hand frame, 274 mm off, so it never cut anything; it is now in the hand frame and
  smoothed. Found by the ROM check once the ears rose.
- Frame distal: idler clevis cheeks 2.6 mm thick, radius 4.5, on 3 x 8 pins (the seat hung on
  1.1 mm round the pin), two more ties per post found by search to solid shell or cradle,
  and a 3 mm lane plate at the bank end that holds the lane-end turns (they were sites in
  air). Spot FEA: fdp_middle 0.09 to 0.41, wfx_flexor 0.03 to over 0.41, lowest tendon case
  fdp_index 0.23. Still under 2 at 0.8 mm voxels with one-node loads.
- DFM: the proximal phalanges, the middle pads, the trapezium and the thumb proximal are
  opened by a 0.4 mm ball. viaform-report DFM: 1 fail (was 7), the frame at 3 % of wall
  samples under 0.4 mm round the new cheeks and plate; opening the frame cut the plate.
- Item 18, FEA load model: a wrap element loads its side site, 2 mm off the surface in air, and
  a patch with no surface in 1.5 mm falls back to one node. With the contact point given
  instead (scratch test, same FEA): thumb_metacarpal FPL 0.26 to over 1.58, trapezium TAB
  adductor 0.33 to 0.84, carpus EPL 0.50 to 1.24, palm fdp_index 0.52 to over 0.6. The
  generative change (arc pressure, rod bores as bearings, no one-node fallback) is asked of the
  FEA workstream in GAPS. The M3 preload rule holds the part on its pins, not the clamped face.
- Export: written whole in a temp folder (checks.json, GLBs, STEP, parts, plates, slice, docs)
  and swapped in; red checks are not published.

## Sim run on e689dfa2, tendon arms (2026-11-28, export 07fb47a1)

- Sim on e689dfa2 (snapshot `handkit/sim/runs/cad_snap/e689dfa29e70`, recalibrated, tendoncheck
  as on 372461ad: every wrist arm matches, FDP and FPL 2.0 mm). te68, CEM 8 iterations from t37
  on training seeds, held-out 2000 throws from seed 1e9: 30.20 %, against 28.15 % for t37 on
  372461ad; t37 not retrained on e689dfa2 gets 27.90 %, so the gain comes from the retraining
  and the CAD change is neutral for the catch. Drops 63 to 50, penetrations 18 to 10, bounces
  1101 to 1092 (thumb-first 31 % to 29 %), 546 of 604 catches end on the palm, none on the
  70 deg flexion stop. Interim episodes: `docs/handkit/sim/r5/interim_e689dfa2/`.
- WFX: the flexion capacity is unchanged (1.87 N m), the extension capacity rose from 1.87 to
  2.17 N m (dorsal rod higher, arm 14.5 to 16.8 mm). The 2.0 mm flexor arm puts about 1.31 N m
  of grip on the wrist at full grip (0.98 on 1.5 mm), under WFX; the sim WFX peak per catch is
  unchanged (145 to 149 N).
- Sim item 20: the FDP PIP arm is the A3 drum alone (-6.59 with the DIP held, the sim's -6.6);
  crosses_at_home moves the coupled DIP too (-9.96). The EDC numbers are a quarter of one slip
  (whiffletree divisor 4). At the MCP the CAD wrap doubled back when the chord grazed the hood
  drum, so the slip shortened as the MCP flexed (-8 mm/rad); wrap_segment now skips a wrap whose
  side tangent points cross. EDC MCP +8.06 per slip (sim +8.06), PIP +6.43 (sim +6.4), FPL CMC
  flexion -6.12 to -7.0. tendons.json adds `joint_arms_at_home` (each joint alone, others held,
  one-sided values, per-slip arms). Parts and checks unchanged.

## Rest spread and extension stop (2026-11-28, export ca9aace2)

- Proposal B in the CAD: the MCP ligament holds the ring at +5 deg and the little at +18 deg at
  rest (index and middle 0), its hooks 2 mm distal on the knuckles at that spread, the little
  finger's outer loop on a new hook post on the ulnar palm edge; joints carry
  `passive_rest_deg`, poses_deg a "rest" pose.
- Extension stop with a bought part, no printed part added: a lug on the carpus ulnar of the
  extensor lanes strikes an O-ring AS568-004, NBR 90 Shore A (1.78 x 1.78 mm), seated 0.53 mm
  proud on a post in a boss of the forearm_frame. Contact -61.05 deg, the lug lands on the
  PETG boss rim at -62.7 deg, lever 15.97 mm/rad; estimated squeeze law in assembly.json
  `wrist_extension_stop` (to be measured). The firmware keeps -60 deg as its limit (WFX
  braking before it, GAPS).
- Proposal A (pad rebound 0.35) stays sim-only: coupon drop test in
  `docs/handkit/review/pad-coupon-test.md`.
- Sim (snapshot `handkit/sim/runs/cad_snap/ca9aace2ed59`): rest spread and the stop as a soft
  limit read from the CAD. tca9, CEM 8 iterations from tf07 on training seeds, held-out 2000
  throws from 1e9: 32.30 % against 32.05 % (within the noise). Bounces 1068 to 1033, drops 52
  to 66, 579 of 646 catches end on the palm. 17 % of throws touch the O-ring and 9 % bottom on
  the boss; O-ring peak torque median 1.49 N m (p90 2.59) at about 213 deg/s, boss peak p90
  5.2 N m. The ring stores about 8 mJ to the bottom: a thicker section or two rings is the
  next step.

- Export d420e8f4: the stop is two AS568-104 rings (2.62 mm section) in series, contact
  -61.1 deg, PETG bottom -66.55 deg; held-out with tca9 not retrained 32.05 %, 0.15 % of
  throws reach the PETG (9.4 % with the single AS568-004). All pads are TPU 95A (no 85A
  preset for the A1). viaform-report DFM 0 fail.

## Why not frozen

FROZEN needs the coordinator's word that the sim's held-out catch rate is acceptable, and it has
not come; FEA primary cases are still under SF 2 and FEA has not rerun on the structure pass. `docs/handkit/cad/CANDIDATE` carries the sha256 of this export's
assembly.json (d420e8f43aff0cb6379849149ad55ad3bb748862f1f238be48bb9df650862642) so FEA and the
report can run on it.

### Earlier (before the split)

Every CAD check is green (full resolution, 2026-11-27), but FROZEN needs every check of the
plan to pass and it does not: the held-out catch rate is 1.3 %, the FEA requests (23 parts
with a primary case under SF 2) are not fixed, the report's 13 DFM items and the look items
(taper, continuous skin, seam band, cap blend) are not done, and the episodes are not
re-recorded. `docs/handkit/cad/FROZEN` is not written. Current assembly.json sha256:
53b210eb4f5bcf3110001a3be2ff3554d807e7164b2c6de15fcb5340c77525d2 (2026-11-27).
