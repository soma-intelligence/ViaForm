# HandKit design rules (research distillation, 2026-11-26)

What the best open 3D-printable and tendon-driven hands have proven, turned into rules the
HandKit CAD generator (`handkit/cad`), the electronics and the simulation can apply. Baseline is
`handkit/SPEC.md` revision R2: 13 STS3215 (11 flexion + 2 wrist) in the forearm, 5 SC09 on the
abductions, 0.5 mm braided UHMWPE tendons (445 N), PTFE sheaths 1 x 2 mm, closed-loop
antagonists, 3 mm steel pins, PETG structure, TPU 95A pads, joint pulleys MCP 7 / PIP 6 / DIP
coupling 4.5 mm, spool 7.5 mm, firmware tendon cap 110 N, pretension 10 N.

How to read a rule:

- `[Sn]` points to `sources.md`. `(calc)` is arithmetic on SPEC numbers or sourced numbers, done
  here. `(judgement)` is an engineering choice with no direct source; it is a default to test, not
  a fact. `(unverified)` means the source is secondary or conflicting.
- **MUST** rules come from a failure or a number someone measured. **SHOULD** rules are defaults
  that the best hands use.
- Rules that change a SPEC number are flagged **SPEC CHANGE**; the lead decides, then the change
  goes into SPEC.md first.

---

## A. Kinematics and proportions

**A1. Hand length 190 mm and breadth 86 mm are right for a 50th percentile adult male; keep them.**
ANSUR II gives a male P50 hand length of 193 mm and a breadth of 88 mm. The female P50 is
180 / 78 mm [S65].

**A2. Segment lengths: keep the SPEC table, and check it once against the Buchholz paper.**
- The SPEC index ratios are MC 0.374, PP 0.265, MP 0.143, DP 0.118 of HL (calc). These match the
  coefficients usually quoted from Buchholz and Armstrong 1992 [S63].
- The table itself could not be fetched online (unverified), so one person should check it on
  paper.
- Buchholz used only 6 hands. A 2020 refit on X-rays of 71 patients exists if a later revision
  wants better ratios [S64].

**A3. Finger MCP: two separate axes, abduction axis proximal to the flexion axis.**
- Range: flexion 90 deg, active extension 30 to 40 deg, abduction and adduction about 30 deg in
  total [S66].
- The human MCP axis is fixed to within 1.5 mm [S66], so a pin is a good model.
- Put the abduction pin (dorsal-palmar axis) 3 to 6 mm proximal of the flexion pin, as a yoke.
  This keeps the flexion pulley centred whatever the abduction angle (judgement; LEAP v1 uses two
  close motors as a "universal" MCP [S6]).

**A4. PIP and DIP axes are parallel to the flexion creases, slightly palmar of the bone mid-line.**
- Human PIP passes 90 deg; DIP stays just under 90 deg [S66].
- Set the pin 0.5 to 1.0 mm palmar of the phalanx centre line, so the dorsal extensor has the
  longer lever at full extension (judgement from [S66]).
- SPEC ranges (MCP -10..90, PIP 0..105, DIP 0..80) sit inside the human norms [S69][S70].

**A5. Palm arch: allow at least a fixed transverse arch.**
- Each of the 2nd to 5th metacarpals moves about 20 deg when modelled as 3 hinges [S66]. The 5th
  CMC flexes 10 to 15 deg [S75].
- HandKit has no actuator for the arch. Build it in as a fixed shape: ring and little
  metacarpals angled 5 and 10 deg palmar of the index-middle plane (judgement).
- That gives a cupped palm for the ball catch at no actuator cost. A powered arch is a later
  option (LEAP v2 Adv has 2 palm motors [S9]).

**A6. Thumb CMC: two non-orthogonal, non-intersecting axes.**
- Hollister 1992: the flexion axis lies in the trapezium and the abduction axis in the first
  metacarpal. The two axes are fixed, not perpendicular, and do not intersect [S67].
- The in-vivo offset between the axes is about 9 mm [S68].
- A skewed two-axis model fits with 2.0 mm RMS error. A universal joint fits with 3.7 mm [S66].
- Generator rules:
  - Flexion axis first (in the palm base), then the abduction axis, offset 5 to 9 mm distally.
  - Angle between the axes 60 to 80 deg, not 90 (judgement inside the sourced envelope).
  - Opposition test (SPEC): the thumb pad must reach every fingertip pad. Run it on the kin
    model after every change.

**A7. Thumb MCP and IP axes.**
- Thumb MCP flexion axis at 87 +/- 5 % of the metacarpal length; IP axis at 90 +/- 5 % of the
  proximal phalanx, at 83 deg to the bone mid-line [S66].
- Tilt the IP pin about 7 deg from perpendicular. This makes the thumb pad roll toward the
  fingers in flexion (calc from 83 deg).

**A8. Speed reality check.**
- Humans peak at 1,260 to 1,394 deg/s at MCP and PIP [S73].
- STS3215 at 6 V: 0.238 s per 60 deg no load = 252 deg/s at the spool [S57].
- At the joints (calc):
  - MCP (7.5/7 ratio): 270 deg/s, so 0.37 s for 100 deg with no load.
  - PIP (7.5/6 ratio): 315 deg/s.
- The hand closes about 5 times slower than a human. The catch policy must pre-shape early and
  close only the last 30 to 40 deg.
- Do not shrink the spool for speed: force drops in proportion (see C9).

**A9. Fingertip force targets are a third of human, which is right for the hardware class.**
- Human index maximal palmar force: 27.9 +/- 4.1 N [S71]. Key pinch: 116 N in men [S72].
- Open hands:

  | Hand | Fingertip or holding force |
  |---|---|
  | Aero Hand Open | 12 N [S45] |
  | Bowden hand | 18 N [S74] |
  | ORCA (index payload) | 19.6 N [S1] |
  | LEAP (pull-out) | 19.5 N [S6] |
  | RUKA (pinch) | 2.7 N [S33] |
  | BiDex | 2.1 N [S37] |

- R2's 8 to 12 N target is in the class of the good hands. See C10 for whether friction leaves
  enough margin.

---

## B. Joint construction and FDM tolerances

**B1. MUST: pin fits come from a printed coupon, never from nominal geometry.**
- A Bambu-class printer cannot hold better than about 0.1 mm. A 2 mm nominal hole printed at
  1.85 mm (Arachne walls) or 1.60 mm (classic walls) [S76].
- Generator default for a 3 mm dowel:

  | Fit | Hole as modelled | Expected as printed | Use |
  |---|---|---|---|
  | Press | 3.00 mm | about 2.85 to 2.95 mm | Lug that holds the pin |
  | Slip (running) | 3.30 mm | about 3.15 to 3.25 mm | Lug that turns on the pin |

- Basis: printed pin joints need more than 0.2 mm clearance to run [S81]. Yale's reamed fits
  were press at -0.05 mm and running at +0.05 mm on a 1/4 in pin [S23].
- Ship a fit coupon (holes 2.80 to 3.40 mm in 0.05 mm steps, both orientations) as the first
  print. The CAD reads two offsets from a config: `press_offset` and `slip_offset`.

**B2. SHOULD: finish running holes with a 3.1 mm drill, press holes with a 2.9 mm drill.**
- Ream after printing so holes do not depend on slicer and wall mode. RUKA reams warped dowel
  holes with a drill [S34]; Yale reams every pin hole [S23].
- Model running holes 0.1 mm under the drill size, so the drill always cuts.

**B3. MUST: put pin axes along Z (vertical holes) on every phalanx and lug.**
- Print phalanges on their side, so pin holes are vertical and lug loads lie in the layer
  plane.
- Bambu PETG is 48 MPa in XY and 39 MPa in Z [S83]. One older PETG study gives a 40 % drop in Z
  [S127]. Interlayer adhesion of Prusament PETG V0 is 16.4 MPa [S84].
- Vertical holes are also rounder in diameter; horizontal holes droop at the top arc [S78].
- Where a horizontal hole is unavoidable: use a teardrop or flat-top profile, and drill it.

**B4. Lug and boss minimums (3 mm pin).**
- Boss outer diameter at least 9 mm (3 x d).
- Ligament from hole edge to outside at least 2.0 mm (5 perimeters at 0.42 mm).
- Lug width along the pin at least 3.0 mm per side.
- Walls around load-bearing holes: 3 to 6 perimeters is common practice [S87]. The exact
  numbers are judgement; CNC Kitchen-style pin-lug tests were not found.
- Print lugs at 100 % infill (RUKA prints pulleys and finger parts at 100 % [S34]), or with
  6 walls so a 9 mm boss is solid anyway.

**B5. Pin retention: press in one lug, run in the other part, and capture the ends.**
- The pin is pressed into the proximal segment's lugs and runs in the distal segment, or the
  other way round. Never let it run in both.
- Capture the pin ends under the cosmetic shell so a pin that walks cannot fall out
  (judgement).
- Yale uses a press fit in the base and a free run in the finger [S23]. BiDex uses flanged sleeve
  bearings on shoulder screws [S36].

**B6. SHOULD: bush the running side, do not run steel on bare PETG at the MCP.**
- Options, best first:
  1. Flanged oil-impregnated bronze sleeves 3 x 5 x 4 mm, pressed into a 4.9 mm hole.
  2. MR63ZZ ball bearings (3 x 6 x 2.5 mm) where width allows. DexHand uses about 50 small
     bearings [S11]; ORCA uses bearings in its pin joints [S1].
  3. A printed iglidur I180 bushing: 0.8 um/km wear against 13.3 for ABS in igus tests [S86].
- The PIP and DIP can run on bare PETG at first, but plan the bushing pocket anyway
  (judgement).
- The thumb CMC and the wrist carry the highest moments: bearings (MR63 or 693ZZ 3 x 8 x 4).

**B7. Overload: make the MCP dislocate, not break.**
- ORCA seats its pin bearings in arc-shaped grooves that pop out under overload [S1]. CRAFT uses
  a pop-out MCP snap-fit [S39].
- For a ball catch, an impact on a finger is likely.
- Rule: the MCP lug on the palm side is an open C (240 deg wrap) holding the bronze sleeve,
  sized to release at 3 to 4 times the 110 N tendon load (judgement). Test it with a spring
  scale.

**B8. Tolerance class.**
- Mating printed features: ISO 2768-m (+/- 0.1 mm up to 6 mm, +/- 0.2 mm to 30 mm). FDM holds m
  at best [S93][S76].
- Fit-critical features: never tighter than that. Use reamed holes, bought sleeves or
  adjustable parts instead.

**B9. Materials per part.**

| Part | Material | Settings |
|---|---|---|
| Structure (phalanges, palm core, spool, forearm frame) | PETG | 0.2 mm layers, 4 to 6 walls, 40 to 100 % infill (100 % on lugs and pulleys) |
| Hot zone near servo cases | PETG | It stays rigid where PLA creeps above about 50 C (judgement) |
| Pads | TPU 95A | 0.2 mm layers |
| Skins | TPU 95A | 40 to 70 % infill, so the skin stays soft |

- PETG creep under constant load is real and anisotropic [S130][S131], unverified numbers, so
  keep printed parts out of the constant-load path:
  - Tendons bear on steel or on pulleys fixed to the segment they move (C6).
  - Sheath stops carry the reaction through a short PETG column into a screwed metal or thick
    plate, never a thin printed cantilever.
- AmazingHand's TPU tips: direct-drive extruder, avoid high infill, turn off "fill gaps", print
  one part at a time [S15].
- Allowed alternatives: CF nylon (DexHand prints PLA, PETG and CF nylon [S11]). ABS warps on
  large parts [S11].

---

## C. Tendon system

**C1. Line choice: keep 0.5 mm braided UHMWPE, 100 lb class.**
- Proven lines:

  | Hand | Line |
  |---|---|
  | DexHand | Sufix 832, 80 lb [S11] |
  | Yale | Power Pro Spectra [S23] |
  | e-NABLE | 80 lb Spectra [S30] |
  | InMoov, RUKA | 200 lb braid [S18][S33] |

- Avoid:
  - Nylon monofilament: it stretches [S18].
  - Lines thinner than 0.4 mm: 0.3 mm cuts into the plastic after heavy use [S19].
- Dyneema SK75 fibre: 3.5 % elongation at break, modulus 113 GPa [S94].

**C2. MUST: hold tension in two levels, a peak cap and a sustained cap.**
- 110 N is 24.7 % of 445 N (calc). Dyneema creep is low and predictable at 11 to 20 % of the
  break load, and becomes significant near 30 % [S96]. SK75 creeps about 0.1 % per month at 20 %
  [S95].
- Peak cap: 110 N for up to 2 s.
- Sustained cap (held grasp longer than 2 s): 55 N, which is 12 % (calc).
- This lines up with the servo: the STS3215 rated load of 4 kg cm at 6 V [S57] on a 7.5 mm
  spool gives 52 N (calc).
- Firmware: hold mode drops to the sustained cap.

**C3. MUST: no tendon termination may rely on a knot alone.**
- Knots in HMPE keep 35 to 53 %, sometimes as little as 20 % (overhand) [S97][S98][S99].
- Braid fishing knots keep 31 to 70 % [S100].
- At 40 %, 445 N becomes 178 N: only 1.6 x over the 110 N cap (calc), against the SPEC's
  intended 2.
- Termination rule: the tendon wraps 3 full turns around a 3 mm steel pin (or a smooth boss of
  at least 4 mm diameter) before the knot.
  - The capstan effect divides the load seen by the knot by e^(mu theta).
  - UHMWPE on steel: mu = 0.05 to 0.13 [S108]. Three turns = 6 pi rad, which divides the load by
    2.6 to 11 (calc). The knot then sees 10 to 43 N, a safety factor of 4 or more on a
    40 %-efficient knot (calc).
- The knot itself: a figure-8 stopper or a double uni, dressed in a printed pocket. It must
  never be loaded against a flat face; InMoov knots slip on flat fingertips [S19].
- Superseded by NG2 in `dfa-dfm-id.md` (owner: no glue). Use a grooved drum wrap of at least
  540 deg, then a figure-8 loop hooked on a pin under a screwed lid. That termination keeps over
  90 % of the line strength in tests [S154]. InMoov and e-NABLE glue their knots [S19][S31]; HandKit
  does not.

**C4. Bend radius: smallest pulley or pin D/d at least 6, pulleys at least 8.**
- HMPE keeps 100 % of its strength at D/d 8, 65 % at 2 and 50 % at 1 [S99].
- Doubling D/d roughly triples fatigue life [S101].
- 0.5 mm line: pulleys at least 4 mm diameter, termination pins at least 3 mm.
- Every SPEC pulley passes (DIP coupling 9 mm diameter = D/d 18) (calc).

**C5. MUST: the sheath is a compression member; bare PTFE tube is not one.**
- A 1 x 2 mm PTFE tube has a wall area of 2.36 mm2. With E about 0.5 GPa it shortens about 9 %
  under 110 N (calc). On a 250 mm run that is 23 mm, more than the 12 mm the tendon must travel
  for a full MCP stroke (calc).
- That turns into slack, lost stroke and a spongy hand.
- The Bowden hand (STS-class servos) wraps its 1 x 2 mm PTFE in a close-wound steel spring
  (2.0 / 3.2 mm) for this reason [S74].
- Rule: every sheath that ends on two fixed stops (forearm and palm) is either:
  1. 1 x 2 mm PTFE inside a close-wound steel spring of about 2.0 ID / 3.2 OD (best, thin); or
  2. 4 mm bicycle shift housing (compressionless, lined), sourced on Amazon. Inner liner bore
     to be measured; 0.5 mm line fits a 1.2 mm or larger liner (judgement, verify).
- Bare PTFE is allowed only on short guides inside the hand that do not take the reaction
  (routing tubes, as in RUKA's palm and ORCA's thumb path [S1][S33]).

**C6. MUST: the tendon never slides on printed plastic.**
- ORCA and Yale run every tendon tangent to smooth metal pins or rods. Yale drills tendon holes
  tangent to steel pins and minimises ABS contact [S1][S23].
- Sliding contact is allowed only on:
  - Steel pins (3 mm dowels as idlers).
  - PTFE liners.
  - Pulleys fixed to the segment the tendon moves. The tendon rolls on and off without sliding,
    so plain PETG is fine there.
- Every redirect inside a printed part is a 3 mm steel pin, at least.

**C7. Bowden routing through the wrist: sheaths end on both sides, path through the wrist centre.**
- InMoov routes free lines across the wrist, so wrist rotation retensions every finger [S19].
- RUKA-v2 routes through a bore in the spherical wrist joint, close to the rotation centre
  [S35].
- With sheaths fixed at a forearm stop plate and at a palm stop plate, the tendon length no
  longer depends on wrist angle.
- Route the bundle through a hollow 2-DOF wrist (gimbal ring), so the sheaths bend about the
  wrist centre and are not stretched.
- Bore sizing (calc):
  - 22 sheaths of 3.2 mm OD at 60 % packing need a 19.4 mm bore.
  - Make it 22 mm. This assumes the abductions leave the forearm (D6).
  - 32 sheaths (abductions kept in the forearm) need a 23 mm bundle; make the bore 26 mm.

**C8. Sheath bend radius at least 15 mm everywhere, at least 20 mm in the wrist sweep.**
- A 1 x 3 mm PTFE tube is rated at a 12.7 mm minimum bend radius; 2 x 4 mm at 20 to 38 mm [S109].
  The 1 x 2 mm figure was not found.
- The wrist sweep is the worst case: it is where sheaths flex every cycle.

**C9. Pulley and spool radii trade force against speed: keep the R2 numbers, and know the cost.**
- Joint torque = T r. At 110 N: MCP 0.77 N m, PIP 0.66 N m (calc).
- Joint speed = spool speed x R_spool / r_joint (calc, see A8).
- Spool travel (calc):
  - MCP 100 deg x 7 mm = 12.2 mm of tendon = 93 deg of spool.
  - PIP 105 deg x 6 mm = 11.0 mm = 84 deg of spool.
  - Both use under a third of the servo's range, so there is room for tensioner take-up turns
    on the spool.
- Comparison: Aero Hand uses a 9 mm spool, 1.7 to 4.5 mm pulleys, 66 N peak tension, and 12 N
  at the tip [S45].

**C10. Budget friction losses before believing a fingertip force.**
- Friction coefficients:
  - UHMWPE in PTFE-lined sheaths: mu = 0.04 to 0.2 [S106][S107][S110].
  - On steel: 0.05 to 0.13 [S108].
- Capstan loss is e^(mu theta) over the total wrap angle.
- Measured losses in similar hands:

  | Hand | Loss |
  |---|---|
  | MM-Hand (ST3215, 1 mm Dyneema) | 24 % with a 1 m sheath against 0.1 m [S103] |
  | PACT | 24.5 % [S104] |
  | One anthropomorphic finger | 60 % efficiency at 10 N [S105] |

- HandKit estimate: sheath bends about 100 deg in the wrist plus about 45 deg in the palm, and
  pins about 45 deg, so theta is about 3.4 rad. At mu = 0.1 that is a 29 % loss (calc).
- 110 N at the spool becomes about 78 N at the MCP pulley, 0.55 N m (calc).
- On a straight index finger (lever 100 mm) that is 5.5 N, just above the 5 N straight-finger
  target (calc).
- Rule: measure the loss on the first built finger (spring scale at the tip against servo
  load). If it exceeds 35 %, shorten the sheath path before raising the cap.

**C11. Antagonist strategy: keep closed loop (pull-pull) for every powered flexion joint.**
- ORCA, BiDex and InMoov drive flexor and extensor from one spool with no springs [S1][S36][S18].
- Spring or elastic return (RUKA, i2Hand, e-NABLE, CRAFT) costs grip force [S129]
  and adds a spring to tune. Rubber bands fail in heat [S28].
- Closed loop gives an active, fast opening. That matters for the catch: open fast, then close.
- Conditions:
  1. Flexor and extensor wrap pulleys of equal radius at each joint, so the loop length stays
     constant (SPEC already does this).
  2. Each tendon that crosses a proximal joint does so on idler pulleys of equal radius on
     both sides. That joint then causes a linear coupling the firmware cancels (C12).
  3. A tensioner (C13) sets the loop pretension at 10 N.

**C12. Tendons crossing a proximal joint: on its axis or on equal idlers, never on one side.**
- ORCA routes tendons through or near each joint's centre of rotation, so the joints decouple
  [S1].
- HandKit cases:
  - Abduction pin: the PIP and MCP tendons leave their sheaths at the palm stop and pass
    through a slot on the abduction axis. That gives zero coupling.
  - MCP crossing by the PIP loop: equal-radius idlers (3.5 mm, D/d 14) concentric with the MCP
    pin, on both the palmar and dorsal strands.
- Coupling to cancel in firmware (calc): spool_pip = (r_pip q_pip + 3.5 q_mcp) / 7.5, in mm and
  rad. This is the linear coupling already in the SIL emulator (GAPS line SIM 2).

**C13. Tensioner: tool-free re-tensioning at the spool, plus fine adjust at the sheath stop.**
- Every tendon hand needs re-tensioning:
  - ORCA puts a ratchet on the spool for "seconds" re-tensioning and recommends doing it
    periodically [S1].
  - LEAP v2 Adv re-aligns after tendon slippage [S9].
  - RUKA auto-calibrates because tension varies between builds [S33].
  - Slack shows up as control latency [S1].
- HandKit spool: two drums (flexor and extensor) on one hub, each with a 24-tooth face spline,
  locked by one M3 screw (judgement modelled on ORCA's ratchet).
  - Loosen the screw, turn one drum one tooth (0.98 mm of tendon at R 7.5, calc), then tighten.
- At the forearm stop: one hollow M5 barrel adjuster per tendon (bicycle part, bore about
  1.5 mm) for fine adjustment without opening the forearm (judgement).
- Total take-up range at least 8 mm (2 % of a 400 mm tendon; judgement covering braid bedding-in
  and creep).
- Bedding-in: pre-load each tendon at 110 N for 10 min before final tensioning (rigging
  practice, judgement).
- Calibration: find joint limits by stall detection, as ORCA and RUKA do [S3][S33]. Tension
  first, then calibrate [S3].

**C14. DIP coupling: a closed crossed tendon loop of 4.5 / 6 mm radii, with a set-screw tensioner.**
- q_dip = (a / b) q_pip, with a = 4.5 mm on a pulley fixed to the proximal phalanx at the PIP,
  and b = 6 mm fixed to the distal phalanx (calc).
- Use two strands, palmar and dorsal, so the DIP is driven in both directions.
- Shadow couples with a single tendon and leaves the J1/J2 split to dynamics [S42]. Aero uses
  an equality constraint plus a coupling cable [S45]. BiDex uses an anti-parallelogram linkage
  [S37].
- Fallback if the loop creeps: a printed 4-bar with 2 mm pins (BiDex, Inspire style), with no
  tensioning but a slightly non-constant ratio.

---

## D. Actuator packaging in the forearm

**D1. Keep the 11 STS3215 flexors and 2 wrist STS3215 in the forearm, in a ventilated bay.**
- An STS3215 is 45.2 x 24.7 x 35 mm, 55 g, 39 cm3 [S57]. Thirteen of them are 715 g, more than
  ORCA's entire hand (1.2 kg with motors) puts in its fingers.
- A human-size palm (86 x 100 x 28 mm) cannot take even one without growing.
- Every strong open tendon hand puts its strong motors in the forearm: ORCA, RUKA, CRAFT, Shadow
  [S1][S33][S39][S46]. LEAP v1 puts direct-drive motors in the palm and ends up 30 % larger than
  a human hand [S6].

**D2. Layout: two or three rows of 4 to 5 servos, output shafts all on one face.**
- Air gap of at least 3 mm between cases (judgement).
- Tendon stop plate 20 to 30 mm distal of the spools, so each tendon leaves its spool tangent
  and straight. Fleet angle under 4 deg (judgement); a tendon angled off the groove climbs out.

**D3. MUST: cool the bay and derate on temperature.**
- STS3215 protections: torque cut at 70 C, overload at 80 % of stall for 2 s, then holding at
  20 % [S57][S60].
- SO-ARM100 field test [S61]:
  - Static 15 kg cm: settles at 48 C.
  - Continuous oscillation: 71 C after about 110 min.
  - Acceleration setting 2 overheats; setting 5 stays near 60 C.
  - No active shutdown was seen.
- ORCA needs two fans to finish its endurance runs and aborts at 70 C [S1][S2].
- RUKA calls for a ventilated motor housing [S33]; Yale fits a fan on its MX-64 [S23].
- Rules:
  - Fit two 40 or 50 mm 5 to 12 V fans, blowing along the rows through inlet and outlet grilles
    (hidden on the forearm underside).
  - Firmware reads each servo's present temperature, derates the tendon cap by half at 60 C,
    and releases to the sustained cap at 65 C, below the 70 C cutoff.
- 110 N on a 7.5 mm spool = 0.83 N m = 51 % of the 6 V stall of 1.62 N m (calc). That is under
  the 80 % overload trigger, so the servo's own protection will not fire inside the cap.

**D4. Spool and horn.**
- Spool on the STS3215 disc horn, never on the bare spline. Fix it with the horn's own screw
  holes plus the centre screw.
- The horn pattern is not confirmed. The SO-101 community fixes parts to the stock horn with
  4 x M3 x 6 screws [S128], while the CAD assumes 4 x M2 on a 14 mm circle (GAPS CAD line).
  Measure one servo first (MUST).
- Spool core radius 7.5 mm to the tendon centre line.
- Groove 0.8 mm wide and 1.0 mm deep, with flanges 1.5 mm proud. Wraps run in a single layer:
  3 turns of termination wrap (C3) plus the 93 deg working stroke (judgement).

**D5. Cables.**
- Daisy-chain the 3-pin bus with one stub per row.
- Strain-relieve every connector on the frame.
- Keep servo leads away from the tendon fleet.
- Supply leads 16 AWG (SPEC).
- Wires that cross a joint run along the joint axis with a service loop. ORCA's 0.2 mm sensor
  wires broke near the MCP and abduction joints after 4,500 to 7,000 cycles [S1]. Use 30 AWG
  silicone stranded wire, never solid core.

**D6. SPEC CHANGE (recommended): move the 5 SC09 abduction servos into the palm.**
- Each SC09 is 23.2 x 12.0 x 25.5 mm and 13.2 g, with only a 2.3 kg cm stall (SPEC). Abduction
  needs little torque.
- In the palm they drive the abduction yokes through short ball-link pushrods, as AmazingHand
  drives its fingers with SCS0009s from the palm [S14]. AmazingHand's CAD is CC BY 4.0, so its
  link geometry may be reused with attribution.
- This removes 10 tendons and 10 sheaths from the wrist (the wrist bore shrinks from 26 to
  22 mm; C7).
- It removes the abduction tendon friction.
- It frees forearm space for the fans.

---

## E. Fasteners and standards

**E1. Metric only, ISO parts.**
- Socket head ISO 4762 / DIN 912: M2 head 3.8 x 2.0 mm, M2.5 head 4.5 x 2.5 mm, M3 head
  5.5 x 3.0 mm [S91].
- Button head ISO 7380: M3 head 5.7 x 1.65 mm. There is no ISO M2 button head [S92].
- Counterbores: head diameter + 0.5 mm, depth head height + 0.3 mm (judgement on B1
  tolerances).

**E2. Heat-set inserts (CNC Kitchen sizes).**
- M3 x 5.7: 4.0 mm hole, 1.6 mm minimum wall [S88].
- M2 x 3.0: 3.2 mm hole, 1.3 mm minimum wall [S89].
- Hole depth = insert length + 1 mm.
- Install at the print temperature + 10 to 20 C (about 245 C for PETG). Sink 90 %, then press
  flush with a flat tool [S90].
- Pull-out in PETG not found. Never load an insert in pull-out with a tendon reaction (C5).

**E3. No visible screws on the back of the hand (SPEC).**
- Dorsal shells attach by magnets or snaps (G2).
- Every structural screw enters from the palm side, under the TPU palm skin, or from the
  inter-digit faces.

**E4. Safety factors (no authoritative source for printed parts was found; these are project choices).**

| Case | Factor |
|---|---|
| Static strength of printed parts on XY-loaded paths | 2 |
| Anything loading layers in Z (interlayer) | 3 |
| Tendon termination vs knot-reduced break load | 2 (met by C3 at 4 or more) |
| Pins in shear | more than 10 (3 mm hardened dowel, single shear well over 1 kN; calc order of magnitude) |

---

## F. Sensing

**F1. Fingertip force: FSR 400 under each TPU pad, with a rigid backer and a dome actuator.**
- FSR 400: 0.2 N actuation, up to 20 N [S111]. That covers 8 to 12 N.
- ORCA's lesson: when the silicone skin wore and left an air gap, the threshold rose from 0.29 N
  to 6.4 N [S1].
- So: no air gap. The TPU pad carries a 4 mm dome nub that rests on the FSR active area with
  0.3 N preload, and the FSR sits on a flat PETG backer.

**F2. Servo load and current as the backup force sensor.**
- Nori A3 uses the present-current register with a soft TPU finger as a smooth force proxy
  [S114]. LEAP limits current to protect the hand and the object [S6][S7].
- Log the load per servo at 250 to 500 Hz (SPEC). Calibrate it against the FSR on the bench.

**F3. Joint angles from the STS3215 encoder plus tendon geometry; no joint sensors.**
- Calibrate by stall detection at the joint limits [S3][S33].
- Tendon stretch at 110 N on 400 mm of 0.5 mm braid is about 1 to 2 mm (judgement). That is
  about 10 to 15 deg of MCP error at full load. Correct it in the model with a series compliance
  (sim G4).

**F4. Later option: magnetic skin.**
- ReSkin is under $30, runs at 400 Hz and resolves 1 mm [S112].
- AnySkin transfers between skins better: a policy loses 13 % on a new skin, against 43 % for
  ReSkin [S113].
- Keep the pad pocket able to hold a 1 mm magnetic elastomer plus a magnetometer board later.

---

## G. Cosmetics (Figure-like shells)

**G1. Two-layer build: a structural core, plus a dorsal shell and a palmar TPU skin that carry no load.**
- Shells never sit in a load or tendon path.
- 1X NEO wears a soft suit over soft covers [S115]; Optimus panels are described as snap-on
  [S116].
- Figure's attachment method was not found.

**G2. Dorsal shell attachment: locating pins for shear, magnets or snaps for retention.**
- An N52 6 x 2 mm disc pulls about 7.3 N against steel [S117].
- Sideways it holds only about 20 % of pull: for a 9 x 3 mm magnet, 2 kg pull and 0.4 kg
  sideways [S118].
- So never let magnets take shear. Use 2 printed locating pins per shell, plus 2 to 4 magnets
  (6 x 2 mm, pocket 6.1 x 2.1 mm, sealed under 0.6 mm of skin).
- Snap fits in PETG: design the cantilever to 2 % strain for a one-time snap and 1.5 % for
  repeated snaps (calc by analogy). Bayer gives 2.5 % / 1.5 % for PC/ABS [S119], and PETG yields
  at 3.5 to 5.1 % [S84][S85].
- Strain formula: e = 1.5 t y / L^2 [S120].

**G3. Seams.**
- Place the dorsal/palmar parting line on the radial and ulnar mid-lateral line of each finger,
  where human skin changes texture. Keep the gap a constant 0.4 mm, with a 0.3 mm chamfer on both
  edges (judgement).
- Put joint seams on the dorsal side at the joint axis, with overlapping scales (the distal shell
  laps over the proximal one) so no gap opens in flexion.
- Glued covers that bind the knuckle are an InMoov user failure [S19]. Shells must clear the
  full range of motion with at least 0.5 mm, checked in the kin sweep.

**G4. Pads.**
- TPU 95A pads, replaceable, clipped or screwed from the inside.
- ORCA's silicone skin wore out after 2,000 to 4,000 cycles [S1]. Treat pads as consumables and
  print spares.
- RUKA adds 3M friction tape over TPU [S34]. It is an option if the measured friction is too low.

---

## H. Simulation practice

**H1. Two tendon fidelities.**
- Fast (training): a MuJoCo `<fixed>` tendon per actuator, with joint coefficients equal to the
  pulley radii in metres. Drive it with one position actuator on tendon length, and set
  `forcerange` = +/-110 N: the tendon cap becomes the actuator force limit.
- Validation: two `<spatial>` tendons per loop (flexor and extensor). Each runs through sites
  and wraps a `cylinder` geom of the pulley radius on the joint axis, with a `sidesite` on the
  correct side [S50].
- Aero Hand Open (Apache-2.0, Feetech servos) does exactly this: 20 spatial tendons, wrap
  cylinders at the CAD pulley locations, and position actuators on tendon length with kp 1e4 N/m
  [S45].

**H2. DIP coupling as a joint equality.**
- `<joint joint1="dip" joint2="pip" polycoef="0 0.75 0 0 0"/>` [S50][S45].
- Shadow's fixed tendon J0 leaves the split to dynamics. Do not copy that for HandKit, whose
  coupling is kinematic [S42].

**H3. Servo model from the datasheet, not from guesses.**
- STS3215 7.4 V version at 6 V [S57]:
  - Stall 16.5 kg cm (1.62 N m).
  - No load 42 rpm (4.4 rad/s).
  - Stall current 2 A, rated 0.5 A.
  - Backlash 0.5 deg or less.
  - 4096-step encoder.
- Velocity droop kv = tau_stall / omega_0 = 0.37 N m s/rad at the output (calc). At the tendon
  that is kv / R^2 (R = 7.5 mm).
- Armature = J_rotor x 345^2, as in the MuJoCo Playground LEAP method [S53]. The STS3215 rotor
  inertia is unknown, so fit it from a step response.
- Friction about 10 % of maximum torque as the nominal, randomised [S53].
- The SO-101 MJCF (Apache-2.0) uses damping 0.60, frictionloss 0.052, armature 0.028, kp 998,
  kv 2.73 and forcerange +/-2.94 for the 12 V ST3215 [S54]. Use it as a sanity reference only;
  it is the 12 V part at another voltage.
- Current limits: model as a forcerange per actuator, plus the firmware's total-current cap in
  the controller.

**H4. Series compliance.**
- Tendon stiffness: braid EA over length, about 10 kN/m per strand (GAPS SIM line). Model it as
  `stiffness` on the spatial tendon.
- Sheath friction: tendon `frictionloss` sized to the measured no-load drag, plus `armature`
  for reflected motor inertia [S50].
- Load-dependent capstan loss is not a MuJoCo element. Apply it as a control-side force scale
  (1 - loss), randomised over 15 to 35 % (C10).

**H5. Contacts for TPU 95A pads.**
- Use a separate soft class for pads (start from DEX-EE's
  `condim="6" friction="1 0.005 0.0001" solref="-2500 -100"`) and a hard class for links
  (`condim="4"`, `solref="-7000 -167"`) [S43].
- Fit the direct stiffness (the negative solref) from a measured force-indentation slope of a
  printed pad.
- Randomise pad friction 0.6 to 1.2 (judgement; Aero uses 0.7 on tips [S45], LEAP 0.5 [S10]).
- Use `cone="elliptic"`, `impratio` 10 [S42]. Keep `margin` 0.
- Timestep 2 ms, which MuJoCo calls reasonable to slightly high for contact-rich manipulation
  [S50]. Check that the ball does not tunnel at the fastest throw.
- Respect refsafe: solref[0] at least 2 x timestep [S50].

**H6. Collision geometry.**
- Primitives first: one capsule per phalanx, boxes for the palm, a sphere or ellipsoid for the
  pad. Menagerie hands mostly use capsules and boxes, and Aero replaced its meshes with
  primitives [S42][S44][S45].
- Where a mesh is needed (palm cup, thumb web): decompose it with CoACD (obj2mjcf uses it [S62])
  and cap `maxhullvert` at 32 to 64 (judgement).
- Exclude adjacent-link pairs with `<exclude>` (Allegro does this [S44]). Keep finger-to-finger
  and finger-to-palm contacts on: they are what the viaform-phys GAPS line misses.

**H7. Validation protocol (copy Aero Hand Open's, which closed the sim-to-real gap [S45]).**
1. Actuator sweep across ctrlrange, recording joint angles. Fit the tendon-to-joint mapping; the
   target is R2 >= 0.999.
2. Fist excursion: per-tendon travel, sim against hardware. Aero gets 0.04 to 1.4 mm on fingers.
3. Staircase tracking: RMS tendon error. Aero gets 0.29 to 0.45 mm.
4. 10 to 90 % rise time per finger. Aero gets 90 ms in sim against 120 ms on hardware.
5. Fingertip force at the cap against a load cell, straight and curled. This checks C10's
   friction budget.
6. Thermal endurance: 2,000 open-close cycles with temperature logged. ORCA ran 2,250 cycles in
   2.5 h; ORCA v2 ran 3,500 cycles with a 70 C abort [S1][S2].
7. Policy replay open loop, then closed loop. Report catch rates in sim and on hardware.

**H8. Reference models for comparison (all permissive, links in `sources.md`).**

| Model | Use it for |
|---|---|
| Menagerie `tetheria_aero_hand_open` (Apache-2.0) | Tendon modelling |
| Menagerie `shadow_hand` (Apache-2.0) | Human-size proportions and coupling |
| Menagerie `shadow_dexee` (Apache-2.0) | Soft and hard contact classes |
| Menagerie `leap_hand` (MIT) and `wonik_allegro` (BSD-2-Clause) | Dynamics scale |
| `orcahand/orcahand_description` `v2/scene_combined.xml` (MIT) | Closest layout (forearm tendon hand) |
| Menagerie `robotstudio_so101` and TheRobotStudio SO-101 MJCF (Apache-2.0) | STS3215 joint parameters |
