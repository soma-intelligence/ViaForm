# HandKit: design for assembly, for manufacturing, and industrial design (research pass 2, 2026-11-26)

The owner asked for four things:

- easy, logical assembly with no glue;
- design for manufacturing;
- the most advanced CAD design rules;
- a beautiful, state-of-the-art object.

This file turns those into numbered rules the CAD generator (`handkit/cad`) can apply and check. It
extends `design-rules.md`: rule ids there (C3, C5, ...) keep their meaning, and where the two files
disagree, this one wins on assembly and finish.

## How to read it

- **Sources.** `[Sn]` points to `sources.md`; the ids S140 and up were added in this pass.
- **Tags.** `(calc)` is arithmetic done here. `(judgement)` is a default with no direct source, to
  be tested. `(unverified)` means the source is secondary.
- **Baseline.** Today's HandKit has 68 distinct printed parts and about 170 screws in 8 screw
  types (M2 x 6, M2 x 8 self-tapping, M2 x 10, M2.5 x 6, M3 x 8 and M3 x 12 self-tapping, M4, SC09
  horn screws). It also has 18 dowel pins in 9 lengths, a Phillips driver, and "a drop of CA glue
  if loose" in the pad step (`docs/handkit/assembly/steps.md`). The target table in section 5
  measures progress from there.

---

## 1. Design for assembly (DFA)

**DFA1. Count only the parts that must exist (Boothroyd-Dewhurst minimum part count).**

A part stays separate only if at least one answer is yes [S140][S141]:
1. It moves relative to parts already assembled (gross motion only; a snap arm or flexure does
   not count).
2. It must be a different material, or be isolated.
3. It must be separate so other parts can be assembled or serviced.

Otherwise merge it into a neighbour.

For HandKit:
- **Core and shell merge.** Each phalanx core and its dorsal shell are both PETG and do not move
  relative to each other. They may merge into one print, unless the shell must come off for
  service (criterion 3). Ruling: the shell merges into the core on the middle and distal
  phalanges. It stays separate only where it covers a tendon clamp (judgement).
- **Pads stay separate.** The pad is TPU, a different material (criterion 2).

**DFA2. Score the design with the DFA index and aim for 0.25 or more on the hand module.**

- Formula: E_M = 3 x N_min / T_M, where 3 s (2.93 s) is the ideal time to handle and insert one
  part [S140][S142].
- A worked redesign went from 0.29 to 0.90 [S143].
- A secondary grading puts above 0.6 as excellent and 0.4 to 0.6 as good [S141].
- Score each module (finger, palm, thumb, forearm cartridge) separately, using the times in
  DFA3.

**DFA3. Assembly time table used by the checker (Modified Westinghouse chart [S144], seconds added per part).**

| Factor | Cost (s) |
|---|---|
| Needs tweezers | +2.0 |
| Needs another tool | +3.5 |
| Part under 2 mm | +0.6 |
| Part 2 to 6 mm | +0.4 |
| Insert from the side | 1.4 (top-down 0.6) |
| Diagonal or twist insert | 1.7 |
| Insert upward | 2.0 |
| Must be held down while fastening | +1.35 |
| Flexible part (a tendon) | +6.0 |
| One orientation, subtle feature | +1.5 per axis |
| One orientation, obvious feature | +1.0 per axis |

Fastener and process costs [S144][S141]:

| Fastener | Cost (s) |
|---|---|
| Pin | 1.0 |
| Screw | 4.0 |
| Nut | 5.0 |
| Snap or press fit (process) | 1 |
| Screwing (process) | 4 |
| Adhesive (process, before cure) | 11 |

Consequence: a screw plus a nut costs about 9 s, a snap about 1 s (calc). Every glue step costs
11 s plus cure time.

**DFA4. Every insertion is top-down (Z) into the part already lying on the bench.**

- Sideways insertion costs 2.3 x a top-down one; upward insertion 3.3 x (calc from [S144]).
- The generator records an insertion vector for each part and each fastener in
  `assembly/steps.json`. The checker flags any vector more than 30 deg from the module's assembly
  axis.
- Each module has one assembly axis:
  - finger: the palmar face down, parts drop in from the dorsal side;
  - forearm cartridge: the servo face up.

**DFA5. Self-locating parts with lead-in chamfers.**

- Every mating boss, peg and socket gets a 30 deg x 0.5 mm lead-in, the value for manual
  assembly [S141].
- Parts locate on two pins or a key before any fastener goes in, so no part needs holding while
  it is fastened. That saves 1.35 s per part [S144].

**DFA6. Poka-yoke: a part fits only one way, and the way is obvious.**

- Symmetric parts get symmetric features, so they fit either way. Parts that must go one way get
  an obvious asymmetric key:
  - pegs of two diameters (2.5 and 3.5 mm);
  - or a D-flat;
  - never a subtle 0.2 mm difference.
- "Only one way, subtle feature" costs 1.5 s per axis; "obvious" costs 1.0 s [S144]. The real
  cost of the subtle version is a misassembled hand.
- Fingers are keyed per position: the index, middle, ring and little modules carry a key
  pattern on the palm socket, a bar of 1 to 4 dots. A finger fits only its own socket even
  though the lengths differ by only a few mm.
- Left and right parts are never interchangeable by accident: mirror keys.

**DFA7. Number and name every part on a hidden face.**

- Debossed text 0.6 mm deep, at least 10 pt bold on vertical walls and 16 pt on top or bottom
  faces [S145].
- Place it on a face hidden after assembly, for example `I-P2` for index proximal, version 2.
- The plate file and the step list use the same code.

**DFA8. Modular architecture: five plug-in finger and thumb modules, one palm, one wrist, one forearm cartridge.**

- **Precedent.**
  - DLR Hand II has four identical fingers, and the DLR Smarthand has drive modules that can be
    "quickly changed" for repair [S146].
  - Aero Hand Open assembles each finger module separately and then attaches it to the palm, "for
    quick replacement" [S147].
  - The Alt-Bionics Surge swaps a finger by removing 5 screws [S148].
- **Rule.** A finger module contains everything distal of the MCP flexion axis plus its
  abduction yoke. It carries:
  - the PP, MP and DP;
  - the PIP and DIP pins and the DIP coupling loop;
  - the pads;
  - its four tendon ends, with their sheath stop on the module's base block.
- **Attachment.**
  - Mechanical: one M3 screw from the palmar side into a heat-set insert, plus a keyed dovetail
    socket that takes the shear. That is 1 fastener, under the 5 of the Surge.
  - Tendons: the module's sheath stop is a keyed block that drops into a slot in the palm. The
    sheaths from the forearm end there.
  - FSR: a 2-pin JST-SH (1.0 mm pitch) plug on a 60 mm service loop.
- **Forearm cartridge.** The forearm bank is one cartridge: 13 STS3215 on a sled with their
  spools, the fans, the bus harness and the forearm sheath-stop plate. It slides into the forearm
  shell on two rails and is held by 2 captive M3 screws. Servo bus and power use one connector
  pair.

**DFA9. Fewer fastener sizes: two screw types, one hex key.**

- One 2.0 mm hex key covers both screw types (calc from the standard drive sizes [S91][S92]):
  - ISO 4762 M2.5 socket head (2.0 mm hex);
  - ISO 7380 M3 button head (2.0 mm hex).
- Both go into heat-set inserts.
- Servo horn screws are bought with the servos and are the only exception. They are not
  assembly fasteners: the user never removes them.
- Dowels in 3 lengths, not 9: 12, 16 and 22 mm (judgement). Pins shorter than the hole are
  held by end caps (DFA10).
- Drop the Phillips driver.
- Drop the self-tapping screws: they hold only 1 Nm against 3 Nm for inserts, and are not suited
  to parts taken apart regularly [S149][S150].

**DFA10. Captive fasteners and captive pins.**

- Screws that come out for service are retained by a printed collar or a 0.2 mm under-size
  through-hole in the part being removed. They stay in the part when unscrewed (judgement).
- Dowel pins are captured at both ends by the shell or by a snap end cap, never by friction
  alone (B5 in `design-rules.md`).

**DFA11. Tool-less where the load allows.**

Tool-less joints:
- pads, by TPU snap pegs (NG3 annular snap);
- dorsal shells, by magnets plus locating pins (NG9);
- finger FSR plugs and the cartridge connector.

Tooled joints are kept only where a load path or safety needs them:
- the finger module screw;
- the cartridge screws;
- the wrist and servo mounting.

**DFA12. Tendon threading without tweezers.**

- Handling a flexible part costs +6 s and tweezers +2 s [S144].
- Every tendon path inside a module is a continuous channel at least 1.2 mm wide, with a
  funnelled entry: 3 mm mouth, 30 deg cone. A stiffened leader pushes through by hand. Brunel
  threads its tendons with 0.5 mm wire for the same reason [S25].
- Ship a printed threading needle: a 0.8 mm PETG strip with an eye.
- No tendon passes a blind turn. Every bend is either:
  - a pin the tendon is laid over from an open slot (slot width 0.8 mm, closed afterwards by the
    shell); or
  - a PTFE guide pushed in after the tendon.

**DFA13. Serviceability targets.**

- **Replace one tendon in under 10 minutes**, without removing a finger module or opening the
  forearm shell. Sequence:
  1. Lift the dorsal hand shell (magnets).
  2. Open the finger's tendon window (one captive screw).
  3. Release both ends.
  4. Pull the old tendon out through its sheath and push the new one in.
  5. Clamp both ends.
  6. Tension at the spool through the forearm service hatch.
- **Replace any STS3215 in under 15 minutes without touching the hand.**
  1. Open the forearm hatch (magnets).
  2. Undo the 2 servo screws, which are captive in the sled.
  3. Unhook the tendon ends from the spool. The spool comes off with the servo, and the
     tendons stay threaded in their sheaths.
  4. Swap the servo, re-hook, re-tension and re-calibrate by stall (C13).
- There is no published tendon-swap time for any open hand to compare with [S146][S1]. These are
  our targets (judgement).
- Shadow's newer hand swaps a whole hand's cables in the time one cable used to take. DEX-EE
  counts tendon use so tendons are replaced before they fail [S151]. HandKit firmware should
  log tendon cycles per loop for the same reason.

**DFA14. Assembly jigs ship on the plates.**

- Print with the parts:
  - a finger jig that holds a module at 0 deg and at the tension-set angle;
  - a spool jig that holds a spool at its zero while the tendon is clamped;
  - a pin press, a printed arbor that pushes a dowel square.
- Printed jigs cut fixture lead time by about 90 % and cost 40 to 90 % less in industry case
  studies [S152][S153] (vendor numbers, used here only as precedent).

**DFA15. Assembly order is top-down and builds tested sub-assemblies.**

1. Fingers and thumb as modules, each tested on the finger jig for free motion.
2. Palm core with abduction SC09s and sockets.
3. Wrist.
4. Forearm cartridge, bench-tested on the bus before it goes into the shell.
5. Sheaths, tendons, tension.
6. Shells last.

No step undoes an earlier one.

---

## 2. No glue

**NG1. Glue count target: zero.**

- Glue costs 11 s per joint before cure [S144] and is irreversible.
- The current "drop of CA if loose" on the pads is replaced by an annular snap peg (NG3). The tendon knot glue in C3 of
  `design-rules.md` is replaced by NG2.

**NG2. Glue-free tendon termination rated for 110 N: grooved capstan wrap, then a figure-8 loop on a pin.**

Measured strength retained on 2 mm Dyneema [S154] (percent of the rope's breaking load):

| Termination | Strength kept |
|---|---|
| Small block clamp | 28.3 % |
| Clamp plus a stopper knot | 42.9 % |
| Figure-8 loop | 50.9 % |
| Bowline | 47.1 % |
| Grooved pulley wrap, then a figure-8 loop hooked on a pin | above 90 % (91.3 % max) |

- About 368 deg of wrap on a grooved profile (mu 0.084) was enough to bring the tension down to
  what the knot holds [S154].
- Clamps are worse on Dyneema than on steel wire: 28 % against 80 % in the same clamp, because
  synthetic rope slips out [S154].
- **Rule, at every tendon end (phalanx anchor and spool):**
  1. A V-groove drum of at least 4 mm diameter (D/d 8), wrapped 1.5 turns (540 deg).
  2. Then the tendon ends in a figure-8 loop that hooks over a 2 mm steel pin or a printed hook
     in a pocket.
  3. A captive M2.5 screw closes the pocket lid over the loop, so it cannot jump off when slack.
     The screw carries no tendon load.
- Load at the knot (calc): 110 N / e^(0.084 x 3 pi) = 50 N. The knot holds about 50.9 % of 445 N
  = 226 N. Safety factor 4.5 (calc).
- **Spool end:** the same drum-and-hook, so a tendon unhooks in seconds for DFA13.
- **Do not use:**
  - crimped sleeves on Dyneema: no holding data, and fishing practice adds adhesive or a double
    crimp, a sign they slip [S155];
  - set-screw clamps alone: they behave like the 28 % clamp [S154];
  - cam cleats: the smallest found takes 2 to 6 mm line [S156].

**NG3. Snap fits: design formulas.**

- **Cantilever of constant section** [S119][S157]:
  - Deflection y = 0.67 x eps x L^2 / h. Valid for L / h above about 10; below that use BASF's
    Q factor.
  - A beam tapered to h/2 at the tip allows more than 60 % more deflection [S119].
- **Root radius** at least 0.5 x h, never under 0.38 mm. The stress benefit levels off at
  R / h = 0.6 [S119][S120].
- **Mating force:** W = P x (mu + tan a) / (1 - mu x tan a). Use a 30 deg lead angle in and a
  90 deg return for permanent snaps, or 45 deg for snaps that must release [S119].
- **Annular snap** (pad peg into core): P = y x d x E x X. Permissible undercut y = eps x d. Keep
  the joint at least 1.8 x sqrt(d x t) from a tube end [S119].

**NG4. Snap-fit strain limits for printed PETG.**

- Bayer: amorphous plastics may use up to about 70 % of yield strain, and about 60 % of that for
  snaps assembled and released repeatedly [S119].
- PETG yield strain is 3.5 to 5.1 % [S84][S85]. Bambu PETG breaks at 11.2 % in XY and 5.7 % in Z
  [S83].
- HandKit limits (calc):

  | Snap arm | Strain limit |
  |---|---|
  | Printed in the layer plane, assembled once | 2.5 % |
  | Printed in the layer plane, repeated use | 1.5 % |
  | Bending across layers (Z) | not allowed (Formlabs also says to orient arms in XY [S158]) |

**NG5. Snap orientation.** Print every snap beam with its length in the layer plane, so it bends
inside a layer, not across layer lines (calc from the Z strain above).

**NG6. Press fits.**

- Dowels: press in one part, slip in the other (B1 and B2 of `design-rules.md`).
- Bearings: a PETG study used a 25.8 mm seat for a 26 mm 608 bearing, 0.2 mm interference
  [S159]. A 0.1 mm undersize pocket in ASA gave a hand-press, free-running fit [S160].
- For the MR63 / 693 bearings and bronze sleeves:
  - model the seat 0.10 mm under nominal;
  - print the B1 coupon;
  - finish holes with a drill one size under when the coupon says so.

**NG7. Heat-set inserts versus captured nuts.**

CNC Kitchen, PETG, M3 [S149]:

| Method | Torque | Pull-out |
|---|---|---|
| Heat-set insert | 3 Nm | 119 kg |
| Hex nut in a side pocket | about 2 Nm | 86 kg |
| Hex nut in a bottom pocket | about 2 Nm | 166 kg |
| Self-tapping screw | 1 Nm | 118 kg |

M3 inserts reach about 1,400 N pull-out, and strength drops once the hole grows past 4.1 to
4.2 mm [S161].

Rules:
- **Inserts** wherever a screw is removed for service. They are the best on torque and on
  repeated assembly.
- **Captured nut in a bottom pocket** only where pull-out is the main load and the nut sits
  behind the load: the forearm cartridge rails and the wrist servo mounts.
- **Self-tapping:** none.

**NG8. Living hinges in TPU.**

- 0.4 to 0.6 mm thick, at least 2 layers, length at least 4 x thickness [S162].
- Use them for the pad service flap and the cable-window lids, in TPU 95A only, printed flat
  with the hinge in the layer plane.
- TPU cycle data was not found, so treat them as service parts (judgement).
- Never a living hinge in PETG.

**NG9. Magnets for cosmetic shells.**

- A 6.35 x 3.2 mm N52 disc pulls 12.7 N; the N35AH high-temperature grade pulls 8.5 N [S163].
  The 6 x 2 mm N52 disc pulls 7.3 N [S117]. Shear holding is about 20 % of pull [S118].
- N52 loses strength above 80 C [S164]. In the forearm, near servos that run to 70 C, use AH or
  SH grades.
- Install glue-free by a print pause: pause before the first layer that covers the pocket, and
  leave about 2 layer heights of depth clearance [S165]. The magnet is then captive with no glue.
- Polarity is keyed. The checker verifies that a shell's magnet pattern matches its socket and
  is not symmetric under a 180 deg flip, so a shell cannot go on the wrong way.

---

## 3. DFM for FDM (DfAM)

**M1. Orientation is decided per part, by load first, then by visible faces.**

- Bambu PETG HF: 34 MPa in XY against 23 MPa in Z, so Z is 68 % of XY. Bending is 64 MPa in XY
  against 48 MPa across layers [S166].
- Horizontal parts can be up to 50 % stronger than vertical ones (secondary [S167]).
- Phalanx cores are printed on their side, pin axes vertical (B3).
- Shells are printed with the visible dorsal face up, or on its side when the curvature demands.
  Never on supports on a visible face.

**M2. Overhangs.**

- Design to 45 deg without support. That is the general rule and the Fusion additive default
  [S168][S169].
- Modern printers reach 60 to 75 deg [S168], so the checker allows 50 deg on hidden faces.

**M3. Bridges.**

- Keep them under 5 mm on visible faces, where Hubs says sag marks start, and under 10 mm on
  hidden faces [S170][S171].
- PETG bridges poorly: one P1S user could not bridge more than 3 mm cleanly [S172].
- Prefer arches or 45 deg roofs over flat PETG bridges.

**M4. Self-supporting horizontal holes.**

- Teardrop tops (a 45 to 50 deg overhang top) support themselves at any size [S173][S174].
- Holes that are fit-critical (pins, sleeves) are vertical. Otherwise teardrop them and drill
  them.

**M5. Chamfer, not fillet, on bed-facing edges.**

- A fillet against the bed becomes a steep overhang [S168]. Hubs recommends a 45 deg chamfer
  [S170].
- HandKit: 0.6 mm x 45 deg chamfer on every bed edge, which also absorbs elephant foot
  (judgement).

**M6. Elephant foot.**

- The slicer compensates: the Bambu Studio default is 0.15 mm on X and P series, 0.075 mm on
  the A1 [S175].
- The CAD adds no own offset on the first layer except the M5 chamfer. A coupon checks the result.

**M7. Minimum features for a 0.4 mm nozzle.**

| Feature | Minimum |
|---|---|
| Wall | 0.8 mm [S170][S176]; structural walls are whole multiples of the 0.45 mm line width (0.9, 1.35, 1.8 mm) [S168] |
| Printed pin | at least 3 mm, and under 5 mm needs a root fillet; HandKit pins are steel dowels anyway [S170][S177] |
| Print-in-place clearance | 0.3 to 0.4 mm [S168][S178] |
| Embossed or debossed text | 0.6 mm depth, size per DFA7 [S145] |
| Vertical hole | prints undersize: drill to final size [S170] |

**M8. Tolerances per feature type.**

| Feature | Allowance (applied by the generator) | Basis |
|---|---|---|
| Press hole for a 3 mm dowel | 3.00 mm modelled, drilled 2.9 mm | B1, B2 |
| Running hole on a dowel | 3.30 mm modelled, drilled 3.1 mm | B1, B2 |
| Bearing or sleeve seat | nominal - 0.10 mm | NG6 |
| Heat-set insert hole | M3 4.0 mm, M2.5 3.6 mm, M2 3.2 mm; depth = length + 1 mm | E2 |
| Sliding fit (dovetail, rail) | 0.20 mm per side | [S81] |
| Print-in-place gap | 0.35 mm per side | M7 |
| Shell to core, hidden | 0.30 mm | judgement |
| Shell to shell seam, visible | 0.30 to 0.40 mm gap, 0 +/- 0.1 mm flush | ID5 |

- Basis for all of these: about 0.1 mm printer accuracy [S76]. The M2.5 insert hole is
  judgement.
- Everything is verified by the coupon printed first.

**M9. Split to avoid supports, consolidate where there is no reason to split.**

- A part is split only:
  - to remove supports from a visible face;
  - to get pins vertical;
  - for DFA1 criterion 3.
- A split face is a keyed joint (DFA6) held by a fastener or snap, never glue.
- Parts that are split for none of these reasons are merged (DFA1).

**M10. Print-in-place only for non-structural motion.**

- Print-in-place (0.35 mm gap) for cable-window lids, the pad flap and jig clamps.
- Never for a powered joint: its clearance would be twice the pin fit and wear fast
  (judgement).

**M11. Walls beat infill.**

- In CNC Kitchen's tests, more perimeters raise strength more than more infill does. Two to four
  perimeters took a part from about 20 kg to about 33 kg [S179][S180].
- Structural PETG: 4 walls (1.8 mm), 30 to 40 % gyroid elsewhere. Gyroid is near isotropic
  [S181].
- Lugs, pulleys and drums: 100 % infill (RUKA practice [S34]).
- Shells: 3 walls, 15 % gyroid, or solid if under 2.7 mm.

**M12. PETG shrinkage and warp.**

- PETG shrinks about 0.5 to 0.8 % (secondary [S182]).
- Long parts on the 256 mm bed (forearm rails over 150 mm) are scaled by +0.5 % in the slicer
  on X and Y only after a coupon confirms it (judgement).
- Bed 70 C on textured PEI, no glue on the plate [S183].
- Bambu does not recommend annealing PETG HF [S166].
- Dry the filament at 65 C for 8 h [S166].

**M13. No stress raiser across layer lines.**

- Every internal corner in a load path gets a fillet of at least 0.5 x wall, from snap-fit
  practice [S119].
- Any notch, hole or text sits at least 3 mm from a layer-plane root carrying bending
  (judgement).
- Holes for pins are never placed where a layer line runs tangent to the hole edge in the load
  direction (B3).

**M14. Supports only on hidden faces, and measured.**

- The checker computes:
  - support volume per part, from the Fusion-style overhang test at 45 deg [S184];
  - overhang area fraction, the share of downward facets more than 45 deg from vertical.
- Target: zero support on visible faces, and under 5 % of part volume on hidden ones
  (judgement).

---

## 4. Industrial design (state of the art)

**ID1. Surfaces are curvature-continuous (G2) wherever light can run across them.**

- **Definitions** [S185]:
  - G0: shared position. Zebra stripes break here.
  - G1: shared tangent. Stripes kink.
  - G2: equal curvature. Stripes flow.
  - G3: equal curvature rate.
- Class-A surfaces aim for perfect highlight reflections, often with G3 between patches [S185].
- A plain fillet tangent to a flat face makes curvature jump from 0 to 1/r, which reads as a
  hard line under a highlight. A superellipse or squircle blend ramps curvature smoothly
  [S186].
- **Rule.** Every visible blend between dorsal shell faces is a curvature-continuous blend:
  - a superellipse exponent 4 to 5; or
  - a G2 variable fillet.
  Plain fillets are allowed only on hidden or functional edges.

**ID2. Radius hierarchy: three families, used consistently.**

- **Large:** 30 to 80 mm, the dorsal crowns of the shells.
- **Medium:** 3 to 6 mm, the shell edges and joint covers.
- **Small:** 0.6 to 1.0 mm, every remaining visible edge, including seam edges.
- No visible edge is sharp, and no visible radius falls outside a family (judgement).
- Molding practice: inner radius 0.5 to 0.75 x wall, outer = inner + wall, which keeps walls
  uniform [S187].
- Model large radii first, then the smaller ones [S188].

**ID3. Parting lines lie on character lines.**

- Seams run where the form already changes direction:
  - the radial and ulnar mid-lateral line of each finger;
  - the dorsal joint axis at each knuckle;
  - the palm to wrist transition.
- They are never placed in the middle of a highlight (G3 of `design-rules.md`, and [S189]).

**ID4. Seams are designed shadow lines.**

- Each shell seam is a deliberate reveal: an overlapping rim over a lip (an "underbite"). It
  hides FDM flatness errors, locates the halves and stiffens the edge [S190].
- Reveal width 0.6 mm and depth 1.0 mm (judgement).

**ID5. Gap and flush targets.**

- Car bodies run 4 to 5 mm gaps at +/- 1 to 1.5 mm [S191]. Uniformity matters more than size: a
  1 to 2 mm variation along a panel is very noticeable [S192].
- No published consumer-electronics gap figure was found. Molded plastics hold about +/- 0.1 mm
  [S189].
- HandKit targets, sized to FDM's about 0.1 mm accuracy [S76]:

  | Measure | Target |
  |---|---|
  | Visible gap | 0.4 mm nominal, +/- 0.1 mm |
  | Flush | 0 +/- 0.1 mm |
  | Gap variation along any one seam | 0.1 mm or less |

- The checker measures them on the assembled mesh at 0 deg and at full flexion (judgement).

**ID6. No visible fastener on the back or sides of the hand.**

Every fastener is hidden in one of three places:
1. under a removable pad;
2. under the magnet-held dorsal shell;
3. inside the inter-digit faces or the palm skin.

The checker ray-casts from 26 viewing directions over the dorsal hemisphere and flags any visible
fastener head (judgement).

**ID7. Visual language, from the references.**

- **Figure 03:**
  - soft goods (textiles over multi-density foam) that come off without tools;
  - softer fingertips with tactile sensors down to 3 g;
  - a palm camera.
  Source: [S193][S194]. Its hand colours are not stated officially; judge only from Figure's own
  photos.
- **Apple:** unibody forms with consistent, curvature-continuous radii [S186][S195].
- **Dyson:** functional parts exposed and colour-coded by purpose, with the touch points marked
  in one accent colour [S196].
- **HandKit language:**
  - dark matte dorsal shells read as one continuous unibody per segment;
  - soft grey TPU pads show where the hand touches;
  - one accent colour marks only the service touch points: tendon windows, the cartridge latch
    and the finger release screw (Dyson rule);
  - the Voronoi lattice only on the dorsal shells, with its borders closed.
- **Optimus Gen 3** has 22 DOF in the hand with forearm actuators and tendons [S197]. It is the
  closest commercial architecture. Its cover design is not public.

**ID8. CMF for FDM.**

- **Shells:** matte black PETG, or PETG HF. PLA Matte has similar strength (32 / 25 MPa) but a
  low glass transition, so no PLA near the servos [S166][S198].
- **Visible curved faces:**
  - variable layer height down to 0.08 to 0.12 mm (unverified figure; Bambu adaptive layers
    [S199]);
  - seams painted onto the hidden ulnar side, scarf seam on [S200].
- **Ironing** only on the few flat visible faces; it does nothing on curved shells [S201].
- **Fuzzy skin** on the palm and forearm grip zones as a deliberate texture: start at thickness
  0.3 mm, point distance 0.8 mm (PrusaSlicer defaults [S202]). Bambu defaults were not
  confirmed.
- **Bottom faces** on textured PEI, so the bed side matches the fuzzy or matte top [S183].
- **Pads:** TPU 95A in grey. TPU 95A elongation is over 700 % in XY [S203].
- **No paint** in the base build. Post-processing is optional, never required.

**ID9. Proportions.**

- The hand keeps the SPEC dimensions: length 190 mm, breadth 86 mm, palm 28 mm thick
  (A1, A2 of `design-rules.md`).
- Shells add at most 1.5 mm per side over the core, so fingers stay 18 to 20 mm thick
  (judgement).
- The forearm cartridge is allowed to grow, but its cover tapers into the wrist with a G2
  transition. The wrist is the narrowest point of the silhouette, as on a human arm.

---

## 5. Automatic checks for the CAD generator, and HandKit targets

The checker runs after every build. It writes `docs/handkit/cad/checks.json` (the CAD
workstream's file) and fails the build on any red line.

### 5.1 Checklist

| # | Check | How it is computed | Rule |
|---|---|---|---|
| K1 | Distinct printed parts and total part count per module | assembly.json occurrences | DFA1 |
| K2 | DFA index per module | E_M = 3 N_min / sum of DFA3 times; N_min from the three criteria tags each part carries | DFA2, DFA3 |
| K3 | Fastener types and count, tool set | BOM rows of type screw / nut / insert; drive size per type | DFA9 |
| K4 | Glue count | any step text or BOM line with glue, CA, epoxy | NG1 |
| K5 | Insertion directions | angle between each part's insertion vector and the module axis; upward = red | DFA4 |
| K6 | Poka-yoke | for each part with a required orientation, test the other 3 rotations about the insertion axis for interference-free fit; any fit = red | DFA6 |
| K7 | Part labels | every part has a debossed code on a face hidden in the assembled state | DFA7 |
| K8 | Tendon path | channel width at least 1.2 mm along the path, funnel at entries, no blind bend; path length per loop is constant over the joint sweep (closed loop) | DFA12, C11 |
| K9 | Service time estimate | sum of DFA3 times for the tendon swap and servo swap sequences | DFA13 |
| K10 | Support volume and overhang fraction | 45 deg facet test per part in its print orientation; support on visible faces = red | M2, M14 |
| K11 | Bridges | horizontal downward spans over 5 mm (visible) or 10 mm (hidden) | M3 |
| K12 | Minimum wall and feature | wall thickness map from SDF or ray test; under 0.8 mm = red; structural walls snapped to 0.45 mm multiples | M7 |
| K13 | Hole orientation | fit-critical holes vertical in the print frame; horizontal holes have teardrop tops | B3, M4 |
| K14 | Bed edges | every edge on z = 0 has the 0.6 mm chamfer | M5 |
| K15 | Snap strain | eps = y h / (0.67 L^2) per snap arm; at or under 2.5 % (one-time) or 1.5 % (repeated); arm in the layer plane | NG3 to NG5 |
| K16 | Clearances and interference | minimum distance between parts over the full joint sweep; shells clear by at least 0.5 mm | G3 |
| K17 | Gap and flush | sample visible seams every 2 mm, gap 0.4 +/- 0.1 mm, flush 0 +/- 0.1 mm, variation 0.1 mm or less, at 0 deg and at full flexion | ID5 |
| K18 | Curvature continuity | on the shell meshes: flag dihedral angles above 10 deg on visible faces outside the small-radius family (G1 breaks), and jumps in vertex mean curvature (cotangent Laplacian [S204]) above 50 % across blend boundaries (G2 breaks) | ID1, ID2 |
| K19 | Visible fasteners | ray casts over the dorsal hemisphere hit no fastener head | ID6 |
| K20 | Magnet keying | shell magnet pattern not symmetric under 180 deg flip; polarity matches the socket | NG9 |
| K21 | Termination | every tendon end has a 540 deg or larger grooved drum (at least 4 mm) plus a hook pocket | NG2 |
| K22 | Label for fit coupons | the coupon plate exists and comes first in the plate list | B1, M8 |

Notes on K18: the 10 deg and 50 % thresholds are judgement, because no published mesh threshold
was found. The proxy follows the discrete-curvature literature (angle defect and dihedral mean
curvature [S204][S205]).

### 5.2 HandKit target table

| Metric | Baseline (current CAD, 2026-11-26) | Target |
|---|---|---|
| Distinct printed parts | 68 | 55 or fewer (shell merged into core on MP and DP, DFA1) |
| Screws in total | about 170 | 60 or fewer |
| Screw types | 8 | 2 (M2.5 ISO 4762, M3 ISO 7380) + servo horn screws |
| Tools to assemble | Phillips PH0, others | one 2.0 mm hex key (+ drill bits for reaming, soldering iron for inserts) |
| Dowel lengths | 9 | 3 |
| Self-tapping screws | 63 | 0 |
| Glue steps | pads "if loose", knots in C3 | 0 |
| Fasteners per finger module to the palm | not modular | 1 screw + keyed dovetail + sheath block + 1 FSR plug |
| Forearm bank | loose servos | 1 cartridge, 2 captive screws, 1 connector pair |
| DFA index, finger module | not computed | 0.25 or more |
| Upward insertions | not tracked | 0 |
| Tendon swap | not designed | under 10 min, no module removal |
| Servo swap | not designed | under 15 min, hand untouched |
| Support on visible faces | not tracked | 0 |
| Support on hidden faces | not tracked | under 5 % of part volume |
| Visible gap / flush | not tracked | 0.4 +/- 0.1 mm / 0 +/- 0.1 mm |
| Visible fastener heads | none on the back (SPEC) | none from any dorsal or side view |
| G2 blends on visible shell edges | not tracked | 100 % |
| Tendon termination strength | knot + glue (about 40 to 50 %) | 90 % class (grooved wrap + loop on pin), knot load at most 50 N at the 110 N cap |
