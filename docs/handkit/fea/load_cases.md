# HandKit R5 load cases (ViaForm stress tests)

Revision: CAD CANDIDATE, `docs/handkit/cad/assembly.json` sha256
`513c681e0c3c124478ed2d465c3487d9450f1cbbc707ae664326cf80db2dbf47` (2026-11-27, second CANDIDATE:
forearm 317 mm, frame and sleeve split at hand z -215, palm pad rebuilt, palmar TPU pads on the
phalanges).

Owner: strength workstream. Every printed part is checked by ViaForm's own FEA
(`viaform-fea`, generative solid solver) on its real STL with these cases; the machine form of
this page is `handkit_params.json` in this folder, read by
`viaform-fea docs/handkit/cad/assembly.json --auto --params docs/handkit/fea/handkit_params.json`.
Nothing is placed by hand: fixtures and loads are inferred from the assembly (joints, pins, the
CAD's own studies) by the rules in `docs/generative/STRESS.md`, and each report lists what
was inferred so a person can check it.

Pass criterion (SPEC 4T, Strength): safety factor at least 2 on the material's design strength,
for every part and every case. The safety factor is 1 / max(von Mises / in-layer yield,
interlayer index) (see Materials).

## 1. Actuator and tendon loads

Sources, read 2026-11-27 for the CANDIDATE:
- `handkit/actuator.json` (electronics workstream): muscle unit iFlight XING2 2207 + 6:1
  cycloidal + 8.5 mm spool; steady pull capped at 90 N (`performance_fingers`), wrist 1.8 N m on
  a 14 mm pulley. `impact_peak_tendon_n_sil`: 138.8 N nominal (151.8, 159.7 and 168.0 N at 1.25,
  1.5 and 2 x the rotor inertia), the rotor's momentum into a rigid object with no series spring;
  design load 170 N (fw-core `r5::F_IMPACT_DESIGN`).
- `docs/handkit/fea/load_cases-input.json` (electronics, input to this page): the same impact
  peaks, steady 90 N for 1.5 s then 40 N, wrist loop 120 N steady.
- CAD (`assembly.json` bought springs `spring_sea_*`, `docs/handkit/GAPS.md` CAD line of
  2026-11-27): the flexors FDP2 to FDP5 and FPL now run through a series elastic spring of
  12.5 N/mm, 5 N preload, a hard stop at 74 N after 5.5 mm; past the stop only the line (about
  80 N/mm) is in series. With this spring the CAD computes the tendon impact peak at about
  131 N (139 N with no spring). Used here: 131 N for the sprung flexors, 138.8 N (the SIL figure,
  no spring) for every other motor tendon. The 170 N design load is a check on the tendon line,
  knots, spool and stage; for a printed part it is the 131 N figure scaled by 1.30 (a part with
  SF 2.6 at 131 N keeps 2 at 170 N), and the README gives that column.

| Case | Value | Applied to | Rule |
|---|---|---|---|
| Tendon pull, sprung flexors (FDP2 to FDP5, FPL) | 131 N (impact transient through the 12.5 N/mm spring and its 74 N stop, CAD figure) | same as below | rule 3 |
| Tendon pull, other motor tendons (EDC, EPL, OPP, TAB) | 138.8 N (impact transient with no spring, SIL) | at every site and wrapping cylinder of the tendon on the part, with the resultant of the two tendon segments there, T (u_in + u_out), in the home pose and in the power grasp pose: one case per tendon and pose | auto rule 3, from `assembly.json` `tendons` |
| Wrist tendons (WFX, WDV) | 1.8 N m / 14 mm = 128.6 N | same | rule 3 |
| ORL loops (passive, DIP = 0.7 PIP) | 69 N (half the flexor transient: an assumption, the loop only couples DIP to PIP) | same | rule 3 |
| Joint pin load | 2 x 90.9 x sin(45 deg) = 128.6 N, along the part and across it | every load pin (a joint whose parent is the part's link) | rule 2, `pin_force` |
| Wrist flexion and deviation at stall | 1.8 N m, carried by the WFX and WDV tendons (128.6 N on a 14 mm pulley), not by the pins: a revolute pin takes no moment about its axis | carpus, palm, forearm frame, through the tendon cases above | rule 3 |
| Pronation torque at stall | 1.8 N m about `forearm_pro` | the PRO coupler (`spool_pro_coupler`), which drives the joint | rule 2b |
| Screw and insert preload | 300 N (an M3 at about 0.5 N m in PETG) | every screw and heat-set insert in the part (`assembly.json` `fasteners`) | rule 6 |

A branch with a divisor (the EDC whiffletree splits one pull over four fingers) carries T /
divisor. The CAD's own generative studies (`docs/handkit/cad/studies/*.json`) run as extra
cases when the CAD writes them (rule 7).

## 2. Impacts (quasi-static peak of a half-sine pulse)

Peak force of a half-sine contact pulse of length t that carries the momentum change m v (1 + e):
F = (pi / 2) m v (1 + e) / t.

| Case | m | v | e | t | F peak | Patch | Parts |
|---|---|---|---|---|---|---|---|
| Tennis ball at 9 m/s | 58 g | 9 m/s | 0.3 | 6 ms | 178 N | 6 mm radius | middle and distal phalanges, tip pads |
| 150 g ball at 9 m/s | 150 g | 9 m/s | 0.3 | 5 ms | 551 N | 5 mm | palm, palm pad, proximal phalanges, thumb metacarpal, thenar pad, MCP ligament |
| 1 m drop on the elbow cap | 2.33 kg (R5: printed 625 g + bought 1,709 g, `assembly.json`) | 4.43 m/s | 0.2 | 5 ms | 3,897 N | 8 mm | `elbow_cap` |
| Fall 1 m on the fingertips | 0.10 kg per fingertip (0.4 kg effective, four tips land together) | 4.43 m/s | 0.2 | 6 ms | 139 N | 4 mm | distal phalanges, tip pads |

Sources and choices:
- Tennis ball mass 56.0 to 59.4 g and rebound 135 to 147 cm from 254 cm (e = 0.73 to 0.76 on a
  rigid floor), ITF Rules of Tennis, Appendix I. Contact on a rigid surface about 4 to 5 ms
  (Cross 1999, "Dynamic properties of tennis balls", Sports Engineering 2). The hand's TPU pads
  are made to kill the rebound (SPEC 4T): e = 0.3 and t = 6 ms on the padded hand.
- 150 g: the top of the SPEC's 2 to 150 g throw range (a baseball is 142 to 149 g). Hard ball on
  a padded palm, t = 5 ms (hard balls on rigid bats are under 1 ms; the 3 to 4 mm TPU pad and
  the yielding wrist stretch it), e = 0.3.
- Drop: free fall from 1 m, v = sqrt(2 g h). Printed shell on a hard floor: t = 5 ms (an
  assumption for a 2 to 3 mm PETG shell over the elbow insert; a softer floor lowers F).
- Fall on the fingertips: the flexor elastics and pads let the fingers give; 0.4 kg of the arm
  is taken to load the four tips together, so 0.1 kg each.
- Quasi-static: the pulses (5 to 6 ms) are long against a printed part's first mode (kHz for
  every part here), so the dynamic amplification is close to 1. ViaForm's impact integrator
  (`solid::dynamics`) is not yet wired to mesh parts (see GAPS.md, FEA lines).

## 3. Static press

| Case | Value | Where |
|---|---|---|
| Fingertip press | 20 N | every hand part, on a 2 mm patch at the surface point farthest from its support, across the part (bending about its joint) |
| Lean on the forearm | 20 N | forearm frame and sleeve, spools, wrist skin (same rule) |

## 4. Fixtures (inferred, per part)

- A part hangs on its proximal joint pin: the joint whose child is the part's link is held on
  its bore wall (rule 1). Load pins are the joints whose parent is the part's link.
- A part whose joints all load it (the forearm spine at the wrist) is held at its far end over
  5 mm (rule 1b): where it mounts.
- A pad or skin, or a shell on a link with a Mech part (the forearm sleeve on the frame), also
  rests on its link's stiffer parts: the surface within 0.6 mm of them is held, and hits and
  presses push it onto them (rule 1c). Without this a tip pad would hang on nothing.
- Secondary holds (rule 1d, new for the CANDIDATE): every case but the screw preloads also
  holds the part's other joint pins, and with fewer than two pins its screw hole walls; the pin,
  press and hit cases also hold the part where a tendon ends on it (the last site of a branch,
  1.5 mm): a tendon's pull comes back through each joint it crosses, the next link is held by
  its own tendons and an actuator holds its position. Before this, many tendon cases hung a part
  (forearm frame, palm) on one pin and the safety factor judged a 10 to 20 mm rigid turn about
  it, not the walls. A part with one pin only (a distal phalanx) is held in its tendon cases on
  a 3 mm patch at its contact point too (the object it closes on: the impact transient is a
  finger hitting a rigid object), and in its pin, press and hit cases at its tendon sites. A
  joint pin along a grid axis with no bore in the part (its axis only passes
  by the part) takes no load and holds nothing.
- Frame joint (new): the forearm frame is printed in two pieces, \`forearm_frame\` (distal) on an
  8 mm spigot into \`forearm_frame_elbow\`, two radial M3 set screws. The pair is also tested as one
  body bonded at the spigot (\`joint_forearm_frame_on_forearm_frame_elbow\`), with every tendon,
  pin, screw and hit case of both pieces and their real supports (the race end, the wrist pin, the
  screw holes): the joint carries the full loads and is reported as its own entry. Bonded means
  the spigot clearance and the set screws' slip are not modelled: the joint figures are for the
  material round the spigot and the screw bosses, not for the screws holding.
- Pads and skins take no bores as pins (their holes are channels): they hang on what they rest on.
- Well-posedness check: a case still held on one pin or one line whose displacement is mostly a
  turn about it (over 80 % of the field), or whose solve does not converge (a mechanism), fails
  as ill posed and the report says why (`ill_posed`).
- A part with no joint (pads, the sleeve, spools) is held on its bores when the voxels show
  any (radius 0.6 to 8 mm, the longest one), else on its bed face (rule 1 fallback, a guess the
  report flags).

## 5. Materials (FDM, printed on the bed as the STL is written: build direction +Z)

| Material | E in layer | E across layers | in-layer yield | interlayer tensile | interlayer shear | Used for |
|---|---|---|---|---|---|---|
| PETG | 2,000 MPa | 1,700 MPa | 45 MPa | 27 MPa | 24 MPa | shells, carpus, forearm frame and sleeve, elbow cap, spools |
| PLA+ | 3,300 MPa | 2,800 MPa | 52 MPa | 30 MPa | 26 MPa | (none in R5; for jigs) |
| TPU 95A | 26 MPa | 22 MPa | 8 MPa (at 30 % strain) | 5.5 MPa | 5 MPa | MCP ligament, wrist skin |
| TPU 85A | 12 MPa | 10 MPa | 4 MPa (at 30 % strain) | 2.8 MPa | 2.5 MPa | tip pads (20 % gyroid), palm pad (12 % gyroid), thenar pad |

- PETG: Prusament PETG technical data sheet (tensile yield 47 +- 2 MPa, printed XY; tensile
  modulus about 2.0 GPa); taken at 45 MPa.
- Layer knock-down: FDM interlayer (Z) strength is 50 to 70 % of the in-layer value and the Z
  modulus 80 to 90 % (Ahn, Montero, Odell, Roundy and Wright 2002, "Anisotropic material
  properties of fused deposition modeling ABS", Rapid Prototyping Journal 8(4); Kovan, Altan
  and Topal 2017 on PLA/PETG interlayer bonding; Torre et al. 2020). Here: 0.6 x strength,
  0.85 x modulus; interlayer shear 0.9 x interlayer tensile (assumed).
- PLA+: eSun PLA+ data sheet (tensile 52 to 60 MPa, modulus 3.3 GPa), same knock-down (0.58).
- TPU 85A (CANDIDATE pads): NinjaFlex 85A data sheet (tensile modulus 12 MPa, 26 MPa at
  660 % elongation), design stress at 30 % strain, interlayer 0.7 x; same screening caveat.
- TPU 95A: secant modulus about 26 MPa (Ninjatek Cheetah / Prusament TPU 95A data sheets);
  design stress taken at 30 % strain. A linear model on an elastomer is a screening figure: a
  TPU part under SF 2 here is checked for strain, not rejected.
- Failure index: von Mises over the in-layer yield, and the quadratic interlayer traction index
  sqrt((sigma_n+ / Z)^2 + (tau / S)^2) on the layer plane (Camanho and Davila 2002, the usual
  delamination criterion; compressive sigma_n does not open a layer). The worse governs.

## 6. Modelling notes

- Mesh: each part's STL voxelised at about 250,000 solid voxels, never under 0.3 mm; the
  report gives the voxel and the fill (voxel volume over mesh volume; under 0.9 means thin walls
  were lost).
- Governing figures leave out the one ring of voxels touching loaded or held nodes (voxel
  contact peaks); the raw peak is in each report beside it.
- Infill (R5 CAD README: 1.2 mm solid skin, 15 % PETG infill, 20 % TPU, spools solid): the
  material deeper than 1.2 mm is a homogeneous core with stiffness and strength x density^1.5
  (cellular solids, Gibson and Ashby, between stretch- and bending-dominated lattices). 15 %
  PETG infill: 5.8 % of the solid's stiffness and strength. CANDIDATE pads: tip pads 20 %
  gyroid under 1.2 mm, palm pad 12 % gyroid under 2 walls (0.8 mm), per the CAD print notes.
