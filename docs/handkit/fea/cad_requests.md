# HandKit CANDIDATE: parts still under safety factor 2 (requests to the CAD workstream)

> Superseded for the figures: this list is from the 513c681e run (2026-11-28). The run on
> CANDIDATE d420e8f4 with the VF-4 load model is in README.md and results.json.

From ViaForm's own stress tests (`viaform-fea --auto --json`, see README.md in this folder), run
on the CAD CANDIDATE: `docs/handkit/cad/assembly.json` sha256
`513c681e0c3c124478ed2d465c3487d9450f1cbbc707ae664326cf80db2dbf47`, parts read from a copy taken
after the sha256 was checked. Target: SF 2 on every case (SPEC 4T). This list replaces the one for
100a572f: only parts that still fail are here (43 of 44; wrist_skin passes), plus the frame joint
as its own entry.

Model, in short: every case holds the part's other seated joint pins (and, with fewer than two
pins, its screw holes, tendon ends, tendon sites or the object it closes on); the sprung flexors
pull 131 N (12.5 N/mm spring, 74 N stop), the other motor tendons 138.8 N; pads are TPU 85A and
do not take bores as pins. Cases marked ILL POSED are a limit of the model (the part still turns
about one line of holds, or the solve does not converge), not a CAD request.

27 entries are MUST FIX: a primary case is under 2 (a tendon at its sites, a pin pushed along the
part, a screw preload). 16 are REVIEW: only pin-across, press, ball, drop or fall cases are under 2
(all TPU pads: a strain screen, see README). Locations are in the part's print frame (its STL),
mm; `candidate/<part>.png` rings the critical point.

Common cause of most MUST FIX lines: the tendon wraps a site (pulley mouth, drum, idler, lane
end) whose resultant is 1.2 to 1.7 times the tendon tension (up to 233 N at the TAB drum, 222 N
at a DIP drum, 194 N at a forearm idler), and the model lands it on a 1.5 mm patch: the peak
sits in the first 1 to 2 mm of PETG under the tendon. Cheap fixes in order: a larger wrap radius
or a longer contact arc at the site, a metal sleeve or eyelet at the worst sites (idlers, pulley
mouths), solid infill and a thicker wall under each site, print orientation so the site's pull
runs along the layers (the interlayer lines).

Highest priority, in order:
1. Frame joint and forearm_frame: SF 0.09 at the fdp_middle idler seat of the distal piece
   (194 N, (107, 101, 108)); the seat moves 15 to 17 mm, so it hangs on a thin wall at this
   voxel (0.79 to 0.91 mm): a solid web or rib from each idler seat to the frame wall. Joined, the
   distal piece's row C and D sites get worse (EDC 0.12, WFX extensor 0.14, fdp_little 0.49)
   because the elbow end is now the support. The joint's set screws
   (`screw_forearm_frame_elbow_3` and `_4`, M3 set screws in the 1.6 mm liner) are at 0.61 and
   0.43 joined, 0.25 and 0.30 on the elbow piece alone: give them bosses, or replace the spigot
   and set screws by a keyed, bolted flange. The model bonds the spigot, so the screws' slip and
   shear are not checked: a flange makes the joint a material question only.
2. elbow_cap: `screw_elbow_cap_1` (M3, PRO unit mount) preload 0.13 at the inner boss
   (128, 129, 103), the end plate screws `screw_elbow_cap_2`, `_4`, `_5` 0.43 to 0.47, the 1 m
   drop 0.09. The M6 loading insert is at 1.43 and its set screw `screw_elbow_cap_6` at 1.85 (CAD
   expected about 2.0): a little more wall round the M6 boss.
3. index and middle proximal (0.24, EDC hood arc, the pad recess thins the core),
   forearm_frame_elbow (0.25, joint set screws, see 1), thumb_metacarpal (0.26, FPL at the CMC
   palmar site), carpus (0.31, EPL on the dorsal carpal rod), thumb_trapezium (0.32, TAB adductor
   drum, 233 N), thumb_distal (0.34, EPL at the IP dorsal drum, 197 N), forearm_sleeve_elbow
   (0.40, its M3 screw preload), palm (0.45, FDP index at the A1 mouth, 201 N in power grasp).
4. The phalanges at their FDP sites (0.41 to 0.79) and the spools (1.67 to 1.97).

Confirmed: little_middle EDC 4.37 (CAD expected about 4.5); the palm now hangs on its wrist
pivot (`wrist_dev`).

At the 170 N design load every FDP and FPL figure scales by 131 / 170.

## Per part

### palm (PETG), min SF 0.02, MUST FIX (primary case under 2)

- little_abd bearing across [bending]: SF 0.02, interlayer, 1299 MPa. Fix: layers open at (96, 156, 8) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- thumb_cmc_abd bearing across [bending]: SF 0.39, ILL POSED (a modelling limit, not a CAD request): rigid rotation: the part is held on one pin or one line only (axis -0.58, 0.81, 0.13) and 95 % of its displacement field is a turn about it (6.59 deg, 7.19 mm): a pin cannot hold that turn, so the stress at its wall judges the turn, not the walls; the part needs a second support.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.45, in-layer, 72 MPa. Fix: peak at (138, 150, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 131 N (power_grasp) [primary]: SF 0.48, interlayer, 21 MPa. Fix: layers open at (141, 124, 20) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fpl 131 N (home) [primary]: SF 0.50, interlayer, 20 MPa. Fix: layers open at (141, 124, 20) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wdv_radial 129 N (home) [primary]: SF 0.57, in-layer, 52 MPa. Fix: peak at (158, 108, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_radial 129 N (power_grasp) [primary]: SF 0.60, in-layer, 53 MPa. Fix: peak at (158, 108, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_ulnar 129 N (home) [primary]: SF 0.61, in-layer, 34 MPa. Fix: peak at (114, 112, 13) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- thumb_cmc_abd bearing along [primary]: SF 0.61, ILL POSED (a modelling limit, not a CAD request): rigid rotation: the part is held on one pin or one line only (axis -0.58, 0.81, 0.13) and 91 % of its displacement field is a turn about it (3.32 deg, 3.69 mm): a pin cannot hold that turn, so the stress at its wall judges the turn, not the walls; the part needs a second support.
- tendon wdv_ulnar 129 N (power_grasp) [primary]: SF 0.62, in-layer, 33 MPa. Fix: peak at (114, 112, 13) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 139 N (home) [primary]: SF 0.66, in-layer, 45 MPa. Fix: peak at (142, 132, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.69, in-layer, 60 MPa. Fix: peak at (97, 153, 22) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 139 N (power_grasp) [primary]: SF 0.79, in-layer, 43 MPa. Fix: peak at (142, 132, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball 150 g 9 m/s [impact]: SF 0.82, in-layer, 52 MPa. Fix: peak at (91, 159, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 139 N (power_grasp) [primary]: SF 0.95, in-layer, 27 MPa. Fix: peak at (155, 110, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 139 N (home) [primary]: SF 1.02, in-layer, 25 MPa. Fix: peak at (155, 110, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_abductor 139 N (home) [primary]: SF 1.17, interlayer, 27 MPa. Fix: layers open at (138, 114, 9) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon epl 139 N (power_grasp) [primary]: SF 1.18, in-layer, 38 MPa. Fix: peak at (150, 111, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (home) [primary]: SF 1.18, in-layer, 38 MPa. Fix: peak at (150, 111, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_abductor 139 N (power_grasp) [primary]: SF 1.21, interlayer, 27 MPa. Fix: layers open at (148, 110, 6) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon tab_adductor 139 N (power_grasp) [primary]: SF 1.22, in-layer, 37 MPa. Fix: peak at (151, 113, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_adductor 139 N (home) [primary]: SF 1.33, in-layer, 34 MPa. Fix: peak at (151, 113, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 131 N (home) [primary]: SF 1.44, interlayer, 27 MPa. Fix: layers open at (132, 114, 21) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fdp_index 131 N (home) [primary]: SF 1.71, in-layer, 26 MPa. Fix: peak at (137, 110, 23) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### palm_pad (TPU 85A), min SF 0.05, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.05, in-layer, 74 MPa. Fix: peak at (167, 107, 23) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 0.53, in-layer, 8 MPa. Fix: peak at (169, 104, 12) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### ring_proximal_pad (TPU 85A), min SF 0.06, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.06, interlayer, 19 MPa. Fix: layers open at (136, 117, 2) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### joint_forearm_frame_on_forearm_frame_elbow (PETG), min SF 0.09, MUST FIX (primary case under 2)

- tendon fdp_middle 131 N (home) [primary]: SF 0.09, in-layer, 501 MPa. Fix: peak at (107, 101, 108) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 131 N (power_grasp) [primary]: SF 0.09, in-layer, 501 MPa. Fix: peak at (107, 101, 108) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 139 N (home) [primary]: SF 0.12, interlayer, 248 MPa. Fix: layers open at (99, 154, 54) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon edc 139 N (power_grasp) [primary]: SF 0.12, interlayer, 248 MPa. Fix: layers open at (99, 154, 54) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fdp_index 131 N (home) [primary]: SF 0.12, ILL POSED (a modelling limit, not a CAD request): near-singular stiffness: the solve stopped at a relative residual of 1.2e-1 after 4000 iterations (something can move freely).
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.12, ILL POSED (a modelling limit, not a CAD request): near-singular stiffness: the solve stopped at a relative residual of 3.5e-2 after 4000 iterations (something can move freely).
- tendon wfx_extensor 129 N (home) [primary]: SF 0.14, interlayer, 240 MPa. Fix: layers open at (158, 103, 54) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wfx_extensor 129 N (power_grasp) [primary]: SF 0.14, interlayer, 240 MPa. Fix: layers open at (158, 103, 54) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wdv_radial 129 N (home) [primary]: SF 0.14, in-layer, 310 MPa. Fix: peak at (150, 154, 53) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_radial 129 N (power_grasp) [primary]: SF 0.14, in-layer, 310 MPa. Fix: peak at (150, 154, 53) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (home) [primary]: SF 0.17, interlayer, 212 MPa. Fix: layers open at (152, 154, 106) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon epl 139 N (power_grasp) [primary]: SF 0.17, interlayer, 212 MPa. Fix: layers open at (152, 154, 106) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_elbow_1 preload [primary]: SF 0.18, in-layer, 253 MPa. Fix: peak at (148, 151, -26) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_ulnar 129 N (home) [primary]: SF 0.23, interlayer, 192 MPa. Fix: layers open at (152, 156, 52) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wdv_ulnar 129 N (power_grasp) [primary]: SF 0.23, interlayer, 192 MPa. Fix: layers open at (152, 156, 52) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon opp_opponens 139 N (home) [primary]: SF 0.27, interlayer, 148 MPa. Fix: layers open at (103, 145, 158) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon opp_opponens 139 N (power_grasp) [primary]: SF 0.27, interlayer, 148 MPa. Fix: layers open at (103, 145, 158) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_6 preload [primary]: SF 0.30, interlayer, 66 MPa. Fix: layers open at (165, 123, -46) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_5 preload [primary]: SF 0.31, in-layer, 146 MPa. Fix: peak at (128, 163, 29) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_8 preload [primary]: SF 0.31, interlayer, 96 MPa. Fix: layers open at (91, 124, -49) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- insert_m3_sleeve_2 preload [primary]: SF 0.32, in-layer, 24 MPa. Fix: peak at (129, 88, -46) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_ring 131 N (home) [primary]: SF 0.33, interlayer, 122 MPa. Fix: layers open at (106, 155, 104) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fdp_ring 131 N (power_grasp) [primary]: SF 0.33, interlayer, 122 MPa. Fix: layers open at (106, 155, 104) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_elbow_4 preload [primary]: SF 0.43, in-layer, 60 MPa. Fix: peak at (86, 128, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 131 N (home) [primary]: SF 0.49, in-layer, 92 MPa. Fix: peak at (97, 116, 145) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.49, in-layer, 92 MPa. Fix: peak at (97, 116, 145) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_elbow_2 preload [primary]: SF 0.57, interlayer, 49 MPa. Fix: layers open at (126, 126, -42) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- insert_m3_sleeve_1 preload [primary]: SF 0.60, in-layer, 75 MPa. Fix: peak at (128, 166, -43) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_elbow_3 preload [primary]: SF 0.61, in-layer, 46 MPa. Fix: peak at (170, 121, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 139 N (power_grasp) [primary]: SF 0.63, interlayer, 64 MPa. Fix: layers open at (97, 116, 145) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon opp_reposition 139 N (home) [primary]: SF 0.64, interlayer, 62 MPa. Fix: layers open at (97, 116, 145) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fpl 131 N (home) [primary]: SF 0.73, interlayer, 50 MPa. Fix: layers open at (148, 106, 154) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fpl 131 N (power_grasp) [primary]: SF 0.73, interlayer, 50 MPa. Fix: layers open at (148, 106, 154) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon tab_adductor 139 N (power_grasp) [primary]: SF 0.81, interlayer, 36 MPa. Fix: layers open at (108, 147, 167) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon tab_adductor 139 N (home) [primary]: SF 0.81, interlayer, 36 MPa. Fix: layers open at (108, 147, 167) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon tab_abductor 139 N (power_grasp) [primary]: SF 1.11, interlayer, 39 MPa. Fix: layers open at (148, 146, 164) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon tab_abductor 139 N (home) [primary]: SF 1.11, interlayer, 39 MPa. Fix: layers open at (148, 146, 164) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wfx_flexor 129 N (home) [primary]: SF 1.25, in-layer, 36 MPa. Fix: peak at (143, 105, 164) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_flexor 129 N (power_grasp) [primary]: SF 1.25, in-layer, 36 MPa. Fix: peak at (143, 105, 164) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### elbow_cap (PETG), min SF 0.09, MUST FIX (primary case under 2)

- drop 1 m on the elbow cap [impact]: SF 0.09, in-layer, 182 MPa. Fix: peak at (172, 124, 142) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_elbow_cap_1 preload [primary]: SF 0.13, in-layer, 96 MPa. Fix: peak at (128, 129, 103) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_elbow_cap_4 preload [primary]: SF 0.43, in-layer, 105 MPa. Fix: peak at (127, 163, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_elbow_cap_5 preload [primary]: SF 0.44, in-layer, 102 MPa. Fix: peak at (127, 93, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_elbow_cap_2 preload [primary]: SF 0.47, in-layer, 95 MPa. Fix: peak at (173, 128, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- forearm_pro bearing along [primary]: SF 1.29, interlayer, 8 MPa. Fix: layers open at (127, 127, 102) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- insert_m6_loading preload [primary]: SF 1.43, in-layer, 31 MPa. Fix: peak at (171, 124, 142) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- forearm_pro bearing across [bending]: SF 1.47, interlayer, 8 MPa. Fix: layers open at (130, 126, 103) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- insert_m3_plate_1 preload [primary]: SF 1.50, in-layer, 25 MPa. Fix: peak at (169, 130, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- insert_m3_plate_4 preload [primary]: SF 1.71, in-layer, 26 MPa. Fix: peak at (126, 97, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- insert_m3_plate_3 preload [primary]: SF 1.79, in-layer, 25 MPa. Fix: peak at (130, 159, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- insert_m3_plate_2 preload [primary]: SF 1.85, in-layer, 24 MPa. Fix: peak at (87, 130, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_elbow_cap_6 preload [primary]: SF 1.85, in-layer, 24 MPa. Fix: peak at (172, 126, 135) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### forearm_frame (PETG), min SF 0.09, MUST FIX (primary case under 2)

- tendon fdp_middle 131 N (home) [primary]: SF 0.09, in-layer, 484 MPa. Fix: peak at (107, 101, 108) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 131 N (power_grasp) [primary]: SF 0.09, in-layer, 484 MPa. Fix: peak at (107, 101, 108) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 131 N (home) [primary]: SF 0.13, in-layer, 358 MPa. Fix: peak at (156, 104, 105) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.13, in-layer, 358 MPa. Fix: peak at (156, 104, 105) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_radial 129 N (home) [primary]: SF 0.17, in-layer, 265 MPa. Fix: peak at (160, 149, 54) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_radial 129 N (power_grasp) [primary]: SF 0.17, in-layer, 265 MPa. Fix: peak at (160, 149, 54) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (home) [primary]: SF 0.18, in-layer, 246 MPa. Fix: peak at (152, 152, 105) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (power_grasp) [primary]: SF 0.18, in-layer, 246 MPa. Fix: peak at (152, 152, 105) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_extensor 129 N (home) [primary]: SF 0.20, interlayer, 227 MPa. Fix: layers open at (158, 103, 53) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wfx_extensor 129 N (power_grasp) [primary]: SF 0.20, interlayer, 227 MPa. Fix: layers open at (158, 103, 53) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wdv_ulnar 129 N (home) [primary]: SF 0.21, interlayer, 207 MPa. Fix: layers open at (152, 156, 52) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wdv_ulnar 129 N (power_grasp) [primary]: SF 0.21, interlayer, 207 MPa. Fix: layers open at (152, 156, 52) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon edc 139 N (home) [primary]: SF 0.21, in-layer, 210 MPa. Fix: peak at (99, 152, 54) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 139 N (power_grasp) [primary]: SF 0.21, in-layer, 210 MPa. Fix: peak at (99, 152, 54) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_5 preload [primary]: SF 0.22, in-layer, 208 MPa. Fix: peak at (127, 162, 29) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 139 N (home) [primary]: SF 0.31, in-layer, 144 MPa. Fix: peak at (105, 145, 158) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 139 N (power_grasp) [primary]: SF 0.31, in-layer, 144 MPa. Fix: peak at (105, 145, 158) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_ring 131 N (home) [primary]: SF 0.32, interlayer, 114 MPa. Fix: layers open at (106, 155, 104) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fdp_ring 131 N (power_grasp) [primary]: SF 0.32, interlayer, 114 MPa. Fix: layers open at (106, 155, 104) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_8 preload [primary]: SF 0.50, in-layer, 90 MPa. Fix: peak at (108, 108, 131) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_adductor 139 N (power_grasp) [primary]: SF 0.62, interlayer, 44 MPa. Fix: layers open at (147, 146, 168) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon tab_adductor 139 N (home) [primary]: SF 0.62, interlayer, 44 MPa. Fix: layers open at (147, 146, 168) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_elbow_4 preload [primary]: SF 0.70, in-layer, 64 MPa. Fix: peak at (86, 129, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 131 N (home) [primary]: SF 0.71, interlayer, 46 MPa. Fix: layers open at (156, 115, 160) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fpl 131 N (power_grasp) [primary]: SF 0.71, interlayer, 46 MPa. Fix: layers open at (156, 115, 160) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_elbow_3 preload [primary]: SF 0.74, interlayer, 55 MPa. Fix: layers open at (170, 128, 6) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_6 preload [primary]: SF 0.95, interlayer, 47 MPa. Fix: layers open at (137, 159, 108) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon opp_reposition 139 N (home) [primary]: SF 1.09, in-layer, 41 MPa. Fix: peak at (112, 152, 157) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 139 N (power_grasp) [primary]: SF 1.09, in-layer, 41 MPa. Fix: peak at (112, 152, 157) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_abductor 139 N (home) [primary]: SF 1.10, in-layer, 41 MPa. Fix: peak at (148, 148, 163) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_abductor 139 N (power_grasp) [primary]: SF 1.10, in-layer, 41 MPa. Fix: peak at (148, 148, 163) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_flexor 129 N (home) [primary]: SF 1.10, in-layer, 41 MPa. Fix: peak at (144, 105, 162) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_flexor 129 N (power_grasp) [primary]: SF 1.10, in-layer, 41 MPa. Fix: peak at (144, 105, 162) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 131 N (home) [primary]: SF 1.27, interlayer, 33 MPa. Fix: layers open at (95, 116, 146) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fdp_little 131 N (power_grasp) [primary]: SF 1.27, interlayer, 33 MPa. Fix: layers open at (95, 116, 146) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### thenar_pad (TPU 85A), min SF 0.11, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.11, in-layer, 25 MPa. Fix: peak at (141, 116, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 0.93, in-layer, 4 MPa. Fix: peak at (140, 114, 0) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_proximal_pad (TPU 85A), min SF 0.14, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.14, in-layer, 20 MPa. Fix: peak at (120, 115, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### index_proximal_pad (TPU 85A), min SF 0.14, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.14, in-layer, 20 MPa. Fix: peak at (120, 116, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_proximal_pad (TPU 85A), min SF 0.18, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.18, in-layer, 17 MPa. Fix: peak at (122, 123, 1) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### thumb_proximal_pad (TPU 85A), min SF 0.19, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.19, in-layer, 16 MPa. Fix: peak at (119, 122, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_distal (PETG), min SF 0.22, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.22, in-layer, 204 MPa. Fix: peak at (126, 129, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.27, in-layer, 170 MPa. Fix: peak at (126, 129, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 131 N (power_grasp) [primary]: SF 0.74, in-layer, 61 MPa. Fix: peak at (121, 121, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 131 N (home) [primary]: SF 0.86, in-layer, 43 MPa. Fix: peak at (125, 128, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_middle 69 N (power_grasp) [primary]: SF 0.87, interlayer, 17 MPa. Fix: layers open at (125, 120, 9) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon orl_middle 69 N (home) [primary]: SF 1.55, in-layer, 12 MPa. Fix: peak at (125, 119, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.75, in-layer, 26 MPa. Fix: peak at (126, 129, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### index_proximal (PETG), min SF 0.24, MUST FIX (primary case under 2)

- tendon edc 35 N (power_grasp) [primary]: SF 0.24, in-layer, 185 MPa. Fix: peak at (136, 108, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 35 N (home) [primary]: SF 0.51, in-layer, 88 MPa. Fix: peak at (136, 108, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.68, in-layer, 30 MPa. Fix: peak at (123, 148, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball 150 g 9 m/s [impact]: SF 0.92, in-layer, 49 MPa. Fix: peak at (128, 157, 14) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 131 N (home) [primary]: SF 1.61, in-layer, 28 MPa. Fix: peak at (123, 114, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_proximal (PETG), min SF 0.24, MUST FIX (primary case under 2)

- tendon edc 35 N (power_grasp) [primary]: SF 0.24, in-layer, 184 MPa. Fix: peak at (136, 106, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball 150 g 9 m/s [impact]: SF 0.51, in-layer, 59 MPa. Fix: peak at (127, 159, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 35 N (home) [primary]: SF 0.53, in-layer, 86 MPa. Fix: peak at (136, 106, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 131 N (power_grasp) [primary]: SF 0.63, in-layer, 33 MPa. Fix: peak at (125, 148, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 131 N (home) [primary]: SF 1.35, interlayer, 31 MPa. Fix: layers open at (121, 112, 12) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### forearm_frame_elbow (PETG), min SF 0.25, MUST FIX (primary case under 2)

- screw_forearm_frame_elbow_3 preload [primary]: SF 0.25, in-layer, 183 MPa. Fix: peak at (107, 153, 35) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_elbow_1 preload [primary]: SF 0.26, in-layer, 173 MPa. Fix: peak at (149, 153, 34) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_elbow_4 preload [primary]: SF 0.30, interlayer, 150 MPa. Fix: layers open at (103, 160, 37) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- insert_m3_sleeve_1 preload [primary]: SF 0.32, in-layer, 140 MPa. Fix: peak at (126, 168, 17) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- insert_m3_sleeve_2 preload [primary]: SF 0.50, in-layer, 51 MPa. Fix: peak at (128, 90, 13) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_elbow_2 preload [primary]: SF 0.87, in-layer, 18 MPa. Fix: peak at (126, 127, 12) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### thumb_metacarpal (PETG), min SF 0.26, MUST FIX (primary case under 2)

- tendon fpl 131 N (home) [primary]: SF 0.26, in-layer, 173 MPa. Fix: peak at (120, 109, 12) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 131 N (power_grasp) [primary]: SF 0.26, in-layer, 172 MPa. Fix: peak at (120, 109, 12) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- thumb_mcp bearing across [bending]: SF 0.34, in-layer, 134 MPa. Fix: pin bearing at (134, 116, 2) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- ball 150 g 9 m/s [impact]: SF 0.39, in-layer, 65 MPa. Fix: peak at (127, 157, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (home) [primary]: SF 0.40, in-layer, 112 MPa. Fix: peak at (137, 110, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (power_grasp) [primary]: SF 0.41, in-layer, 110 MPa. Fix: peak at (137, 110, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 139 N (home) [primary]: SF 1.36, in-layer, 33 MPa. Fix: peak at (125, 112, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 139 N (power_grasp) [primary]: SF 1.38, in-layer, 33 MPa. Fix: peak at (125, 112, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 139 N (power_grasp) [primary]: SF 1.56, in-layer, 27 MPa. Fix: peak at (131, 106, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 139 N (home) [primary]: SF 1.64, in-layer, 27 MPa. Fix: peak at (131, 112, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_distal (PETG), min SF 0.27, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.27, in-layer, 64 MPa. Fix: peak at (126, 130, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.32, in-layer, 55 MPa. Fix: peak at (126, 130, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 131 N (home) [primary]: SF 0.41, in-layer, 54 MPa. Fix: peak at (125, 130, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.42, in-layer, 68 MPa. Fix: peak at (125, 130, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_little 69 N (power_grasp) [primary]: SF 1.12, interlayer, 16 MPa. Fix: layers open at (125, 122, 7) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon orl_little 69 N (home) [primary]: SF 1.68, in-layer, 15 MPa. Fix: peak at (125, 122, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_middle_pad (TPU 85A), min SF 0.28, REVIEW (only conservative bending or impact cases under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.28, interlayer, 4 MPa. Fix: layers open at (136, 123, 2) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### ring_tip_pad (TPU 85A), min SF 0.29, REVIEW (only conservative bending or impact cases under 2)

- fall 1 m on the fingertips [impact]: SF 0.29, in-layer, 12 MPa. Fix: peak at (134, 124, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball tennis 58 g 9 m/s [impact]: SF 0.51, in-layer, 7 MPa. Fix: peak at (134, 124, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 0.91, in-layer, 3 MPa. Fix: peak at (134, 124, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_middle (PETG), min SF 0.29, MUST FIX (primary case under 2)

- middle_dip bearing across [bending]: SF 0.29, ILL POSED (a modelling limit, not a CAD request): rigid rotation: the part is held on one pin or one line only (axis 0.00, -0.00, 1.00) and 87 % of its displacement field is a turn about it (2.75 deg, 2.56 mm): a pin cannot hold that turn, so the stress at its wall judges the turn, not the walls; the part needs a second support.
- tendon fdp_middle 131 N (power_grasp) [primary]: SF 0.47, interlayer, 58 MPa. Fix: layers open at (121, 139, 14) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- middle_dip bearing along [primary]: SF 0.68, interlayer, 20 MPa. Fix: layers open at (128, 122, 7) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- ball tennis 58 g 9 m/s [impact]: SF 1.25, in-layer, 24 MPa. Fix: peak at (128, 147, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 35 N (power_grasp) [primary]: SF 1.40, in-layer, 32 MPa. Fix: peak at (134, 114, 12) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_tip_pad (TPU 85A), min SF 0.30, REVIEW (only conservative bending or impact cases under 2)

- fall 1 m on the fingertips [impact]: SF 0.30, in-layer, 12 MPa. Fix: peak at (123, 123, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball tennis 58 g 9 m/s [impact]: SF 0.50, in-layer, 6 MPa. Fix: peak at (122, 124, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 0.92, in-layer, 3 MPa. Fix: peak at (122, 123, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### index_distal (PETG), min SF 0.31, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.31, in-layer, 147 MPa. Fix: peak at (126, 130, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.36, in-layer, 124 MPa. Fix: peak at (126, 130, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.79, in-layer, 57 MPa. Fix: peak at (121, 122, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 131 N (home) [primary]: SF 0.83, in-layer, 38 MPa. Fix: peak at (125, 129, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_index 69 N (power_grasp) [primary]: SF 0.94, interlayer, 16 MPa. Fix: layers open at (125, 121, 8) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon orl_index 69 N (home) [primary]: SF 1.58, in-layer, 11 MPa. Fix: peak at (125, 120, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### ring_distal (PETG), min SF 0.31, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.31, in-layer, 66 MPa. Fix: peak at (127, 128, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.37, in-layer, 55 MPa. Fix: peak at (127, 128, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_ring 131 N (home) [primary]: SF 0.65, in-layer, 37 MPa. Fix: peak at (125, 128, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_ring 131 N (power_grasp) [primary]: SF 0.67, in-layer, 67 MPa. Fix: peak at (122, 122, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_ring 69 N (power_grasp) [primary]: SF 0.80, interlayer, 19 MPa. Fix: layers open at (125, 120, 8) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon orl_ring 69 N (home) [primary]: SF 1.61, in-layer, 13 MPa. Fix: peak at (125, 120, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### carpus (PETG), min SF 0.31, MUST FIX (primary case under 2)

- tendon epl 139 N (power_grasp) [primary]: SF 0.31, in-layer, 143 MPa. Fix: peak at (139, 145, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (home) [primary]: SF 0.39, in-layer, 115 MPa. Fix: peak at (139, 145, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 131 N (home) [primary]: SF 0.67, in-layer, 67 MPa. Fix: peak at (138, 118, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 131 N (power_grasp) [primary]: SF 0.70, in-layer, 64 MPa. Fix: peak at (138, 118, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- wrist_dev bearing along [primary]: SF 0.80, interlayer, 7 MPa. Fix: layers open at (128, 129, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wfx_extensor 129 N (home) [primary]: SF 0.94, interlayer, 27 MPa. Fix: layers open at (124, 142, 8) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- wrist_dev bearing across [bending]: SF 0.96, interlayer, 7 MPa. Fix: layers open at (129, 128, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wfx_extensor 129 N (power_grasp) [primary]: SF 1.01, interlayer, 25 MPa. Fix: layers open at (124, 142, 8) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### thumb_trapezium (PETG), min SF 0.32, MUST FIX (primary case under 2)

- tendon tab_adductor 139 N (power_grasp) [primary]: SF 0.32, in-layer, 141 MPa. Fix: peak at (122, 131, 14) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_adductor 139 N (home) [primary]: SF 0.32, in-layer, 139 MPa. Fix: peak at (122, 131, 14) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_abductor 139 N (home) [primary]: SF 0.41, in-layer, 109 MPa. Fix: peak at (133, 142, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon tab_abductor 139 N (power_grasp) [primary]: SF 0.43, in-layer, 105 MPa. Fix: peak at (133, 142, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- thumb_cmc_flex bearing across [bending]: SF 0.71, interlayer, 56 MPa. Fix: layers open at (129, 131, 13) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### thumb_distal (PETG), min SF 0.32, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.32, in-layer, 109 MPa. Fix: peak at (127, 126, 15) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (power_grasp) [primary]: SF 0.34, in-layer, 134 MPa. Fix: peak at (135, 120, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.39, in-layer, 88 MPa. Fix: peak at (127, 126, 15) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (home) [primary]: SF 0.48, in-layer, 95 MPa. Fix: peak at (135, 120, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 131 N (home) [primary]: SF 0.62, in-layer, 73 MPa. Fix: peak at (122, 124, 15) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 131 N (power_grasp) [primary]: SF 0.62, in-layer, 73 MPa. Fix: peak at (122, 124, 15) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### ring_middle (PETG), min SF 0.37, MUST FIX (primary case under 2)

- ring_dip bearing across [bending]: SF 0.37, ILL POSED (a modelling limit, not a CAD request): rigid rotation: the part is held on one pin or one line only (axis 0.00, -0.00, 1.00) and 86 % of its displacement field is a turn about it (3.11 deg, 2.85 mm): a pin cannot hold that turn, so the stress at its wall judges the turn, not the walls; the part needs a second support.
- tendon fdp_ring 131 N (power_grasp) [primary]: SF 0.49, interlayer, 52 MPa. Fix: layers open at (121, 138, 7) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon edc 35 N (power_grasp) [primary]: SF 0.74, in-layer, 61 MPa. Fix: peak at (134, 114, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ring_dip bearing along [primary]: SF 0.93, interlayer, 24 MPa. Fix: layers open at (128, 137, 14) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- ball tennis 58 g 9 m/s [impact]: SF 1.28, in-layer, 25 MPa. Fix: peak at (128, 147, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 35 N (home) [primary]: SF 1.72, in-layer, 26 MPa. Fix: peak at (134, 114, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### thumb_proximal (PETG), min SF 0.37, MUST FIX (primary case under 2)

- ball 150 g 9 m/s [impact]: SF 0.37, in-layer, 75 MPa. Fix: peak at (127, 151, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (power_grasp) [primary]: SF 0.61, in-layer, 42 MPa. Fix: peak at (135, 114, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 139 N (home) [primary]: SF 1.05, in-layer, 18 MPa. Fix: peak at (135, 117, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 131 N (power_grasp) [primary]: SF 1.09, in-layer, 26 MPa. Fix: peak at (124, 140, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- thumb_ip bearing across [bending]: SF 1.22, in-layer, 25 MPa. Fix: pin bearing at (122, 142, 10) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.

### index_middle (PETG), min SF 0.40, MUST FIX (primary case under 2)

- index_dip bearing across [bending]: SF 0.40, in-layer, 74 MPa. Fix: pin bearing at (128, 124, 15) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.56, interlayer, 59 MPa. Fix: layers open at (121, 136, 7) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- index_dip bearing along [primary]: SF 0.74, interlayer, 23 MPa. Fix: layers open at (128, 124, 7) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- ball tennis 58 g 9 m/s [impact]: SF 1.27, in-layer, 21 MPa. Fix: peak at (128, 145, 18) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 35 N (power_grasp) [primary]: SF 1.36, in-layer, 33 MPa. Fix: peak at (134, 117, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### forearm_sleeve_elbow (PETG), min SF 0.40, MUST FIX (primary case under 2)

- screw_forearm_sleeve_elbow_2 preload [primary]: SF 0.40, in-layer, 113 MPa. Fix: peak at (128, 84, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_sleeve_elbow_1 preload [primary]: SF 0.84, in-layer, 54 MPa. Fix: peak at (130, 172, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.93, interlayer, 19 MPa. Fix: layers open at (174, 140, 60) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### ring_middle_pad (TPU 85A), min SF 0.45, REVIEW (only conservative bending or impact cases under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.45, in-layer, 5 MPa. Fix: peak at (135, 124, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### index_tip_pad (TPU 85A), min SF 0.50, REVIEW (only conservative bending or impact cases under 2)

- fall 1 m on the fingertips [impact]: SF 0.50, in-layer, 6 MPa. Fix: peak at (134, 133, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball tennis 58 g 9 m/s [impact]: SF 0.58, in-layer, 5 MPa. Fix: peak at (134, 133, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_tip_pad (TPU 85A), min SF 0.51, REVIEW (only conservative bending or impact cases under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.51, in-layer, 5 MPa. Fix: peak at (133, 129, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.58, in-layer, 6 MPa. Fix: peak at (133, 132, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### thumb_tip_pad (TPU 85A), min SF 0.54, REVIEW (only conservative bending or impact cases under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.54, in-layer, 3 MPa. Fix: peak at (124, 121, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.54, in-layer, 4 MPa. Fix: peak at (125, 120, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_middle (PETG), min SF 0.56, MUST FIX (primary case under 2)

- little_dip bearing across [bending]: SF 0.56, in-layer, 81 MPa. Fix: pin bearing at (133, 126, 10) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.63, interlayer, 48 MPa. Fix: layers open at (121, 134, 12) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- little_dip bearing along [primary]: SF 0.89, interlayer, 32 MPa. Fix: layers open at (128, 132, 13) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- ball tennis 58 g 9 m/s [impact]: SF 1.09, in-layer, 26 MPa. Fix: peak at (126, 142, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_proximal (PETG), min SF 0.60, MUST FIX (primary case under 2)

- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.60, in-layer, 36 MPa. Fix: peak at (126, 141, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball 150 g 9 m/s [impact]: SF 0.84, in-layer, 54 MPa. Fix: peak at (127, 151, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 131 N (home) [primary]: SF 1.26, in-layer, 36 MPa. Fix: peak at (123, 119, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### index_middle_pad (TPU 85A), min SF 0.67, REVIEW (only conservative bending or impact cases under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.67, in-layer, 5 MPa. Fix: peak at (121, 130, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### ring_proximal (PETG), min SF 0.77, MUST FIX (primary case under 2)

- tendon fdp_ring 131 N (power_grasp) [primary]: SF 0.77, in-layer, 30 MPa. Fix: peak at (123, 148, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball 150 g 9 m/s [impact]: SF 0.89, in-layer, 50 MPa. Fix: peak at (127, 156, 14) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_ring 131 N (home) [primary]: SF 1.57, in-layer, 29 MPa. Fix: peak at (123, 114, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### forearm_sleeve (PETG), min SF 1.07, MUST FIX (primary case under 2)

- bore 5 bearing across [bending]: SF 1.07, interlayer, 40 MPa. Fix: layers open at (121, 165, 59) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- bore 2 bearing along [primary]: SF 1.84, interlayer, 20 MPa. Fix: layers open at (139, 163, 86) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- bore 2 bearing across [bending]: SF 1.95, interlayer, 19 MPa. Fix: layers open at (139, 163, 86) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### spool_wrist (PETG), min SF 1.67, MUST FIX (primary case under 2)

- tendon wfx_flexor 129 N (home) [primary]: SF 1.67, in-layer, 27 MPa. Fix: peak at (130, 122, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_flexor 129 N (power_grasp) [primary]: SF 1.67, in-layer, 27 MPa. Fix: peak at (130, 122, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_extensor 129 N (home) [primary]: SF 1.85, in-layer, 24 MPa. Fix: peak at (131, 133, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_extensor 129 N (power_grasp) [primary]: SF 1.85, in-layer, 24 MPa. Fix: peak at (131, 133, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_middle_pad (TPU 85A), min SF 1.74, REVIEW (only conservative bending or impact cases under 2)

- ball tennis 58 g 9 m/s [impact]: SF 1.74, interlayer, 1 MPa. Fix: layers open at (136, 127, 2) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### spool_loop (PETG), min SF 1.74, MUST FIX (primary case under 2)

- tendon opp_reposition 139 N (home) [primary]: SF 1.74, in-layer, 26 MPa. Fix: peak at (122, 134, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 139 N (power_grasp) [primary]: SF 1.74, in-layer, 26 MPa. Fix: peak at (122, 134, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 139 N (home) [primary]: SF 1.94, in-layer, 23 MPa. Fix: peak at (132, 135, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 139 N (power_grasp) [primary]: SF 1.94, in-layer, 23 MPa. Fix: peak at (132, 135, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### spool_single (PETG), min SF 1.97, MUST FIX (primary case under 2)

- tendon fdp_index 131 N (home) [primary]: SF 1.97, in-layer, 23 MPa. Fix: peak at (120, 130, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 1.97, in-layer, 23 MPa. Fix: peak at (120, 130, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

