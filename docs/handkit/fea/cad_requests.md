# HandKit R5: parts under safety factor 2 (requests to the CAD workstream)

From ViaForm's own stress tests (`viaform-fea`, see README.md in this folder), run on the R5
parts as exported on 2026-11-27 at 11:36 (`docs/handkit/cad/FROZEN` did not exist yet; rerun
when it does). Target: SF 2 on every case (SPEC 4T).

Every part below is under SF 2 in at least one case. 23 parts are marked MUST FIX: a primary
case is under 2 (a tendon pull at its sites, a joint pin pushed along the part, a screw preload,
the pronation torque), so the load the actuators and fasteners really put on the part breaks
it. 7 parts are marked REVIEW: only the conservative cases are under 2 (pin pushed across
the part, presses, balls, drops, falls, all with the part held rigidly at one pin). Locations are
in the part's print frame (its STL), mm; the PNGs `r5/<part>.png` ring the critical point.

How to read the fix hints: "interlayer" means the layers open (load across the print layers,
whose bond is 0.6 of the in-layer strength), so rotating the part on the bed or thickening the
section across the layers helps most; "in-layer" means the material itself yields there. With 15 %
infill under a 1.2 mm skin, most peaks sit where a thin wall carries the load alone: a local
solid region (100 % infill or a thicker wall round bores, tendon sites and screw holes) is the
cheap fix for most of them.

Highest priority, in order:
1. forearm_frame: SF 0.10 under the wrist tendons (WDV, WFX extensor) and EDC at 129 to 138 N, at
   the tendon lanes near the wrist end; also screw preloads 0.22 to 0.53. Solid infill round the
   lanes and screw bosses, wider lane walls.
2. little_middle (SF 0.10 under the EDC central slip at (134, 119, 5.5)), the proximal phalanges
   (index, middle, ring, little: SF 0.24 to 0.28 under the ORL loop in power grasp, at the PIP
   groove), carpus (0.31, EPL site at (139, 145, 6)), thumb_metacarpal (0.31, EPL site at
   (135, 148, 11)), palm (0.31, OPP reposition site at (134, 103, 18), layers opening):
   thicken the groove and site walls, solid infill there.
3. elbow_cap: screw and M6 insert preload 0.17 to 0.18 at the boss (167, 149, 131), and the 1 m
   drop 0.03 (3.9 kN on 8 mm): a solid boss round the insert and a thicker, ribbed cap.
4. The four spools and the PRO coupler (1.6 to 1.8): one wall step more round the tendon exit.

### elbow_cap (PETG), min SF 0.03, MUST FIX (primary case under 2)

- drop 1 m on the elbow cap [impact]: SF 0.03, interlayer, 725 MPa. Fix: layers open at (168, 148, 131) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_elbow_cap_2 preload [primary]: SF 0.17, in-layer, 175 MPa. Fix: peak at (167, 149, 131) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- insert_m6_loading preload [primary]: SF 0.18, in-layer, 171 MPa. Fix: peak at (167, 149, 131) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- forearm_pro bearing across [bending]: SF 0.63, interlayer, 64 MPa. Fix: layers open at (166, 107, 131) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- forearm_pro bearing along [primary]: SF 0.83, in-layer, 33 MPa. Fix: pin bearing at (166, 105, 131) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.

### palm_pad (TPU 95A), min SF 0.03, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.03, in-layer, 304 MPa. Fix: peak at (86, 116, 24) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 0.40, in-layer, 20 MPa. Fix: peak at (76, 96, 24) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### palm (PETG), min SF 0.05, MUST FIX (primary case under 2)

- ball 150 g 9 m/s [impact]: SF 0.05, in-layer, 762 MPa. Fix: peak at (134, 103, 18) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- little_abd bearing across [bending]: SF 0.19, in-layer, 191 MPa. Fix: pin bearing at (134, 103, 18) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- thumb_cmc_abd bearing across [bending]: SF 0.21, in-layer, 121 MPa. Fix: pin bearing at (139, 105, 16) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon opp_reposition 138 N (power_grasp) [primary]: SF 0.31, interlayer, 103 MPa. Fix: layers open at (134, 103, 18) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon opp_reposition 138 N (home) [primary]: SF 0.32, interlayer, 98 MPa. Fix: layers open at (134, 103, 18) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon opp_opponens 138 N (power_grasp) [primary]: SF 0.34, in-layer, 77 MPa. Fix: peak at (144, 102, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 138 N (home) [primary]: SF 0.35, in-layer, 73 MPa. Fix: peak at (144, 102, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (home) [primary]: SF 0.35, in-layer, 67 MPa. Fix: peak at (139, 105, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (power_grasp) [primary]: SF 0.35, in-layer, 67 MPa. Fix: peak at (139, 105, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 138 N (home) [primary]: SF 0.37, in-layer, 68 MPa. Fix: peak at (139, 105, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 138 N (power_grasp) [primary]: SF 0.37, in-layer, 68 MPa. Fix: peak at (139, 105, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 34 N (home) [primary]: SF 0.51, in-layer, 49 MPa. Fix: peak at (139, 105, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_radial 129 N (power_grasp) [primary]: SF 0.53, interlayer, 57 MPa. Fix: layers open at (134, 103, 18) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wdv_radial 129 N (home) [primary]: SF 0.55, in-layer, 56 MPa. Fix: peak at (139, 105, 16) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_ulnar 129 N (power_grasp) [primary]: SF 0.58, in-layer, 55 MPa. Fix: peak at (134, 103, 18) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_ulnar 129 N (home) [primary]: SF 0.64, in-layer, 54 MPa. Fix: peak at (134, 103, 18) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- thumb_cmc_abd bearing along [primary]: SF 0.72, in-layer, 43 MPa. Fix: pin bearing at (138, 105, 16) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon edc 34 N (power_grasp) [primary]: SF 0.97, interlayer, 28 MPa. Fix: layers open at (139, 104, 16) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- press 20 N [bending]: SF 1.24, in-layer, 36 MPa. Fix: peak at (134, 103, 18) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 138 N (home) [primary]: SF 1.41, in-layer, 28 MPa. Fix: peak at (135, 104, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 138 N (power_grasp) [primary]: SF 1.41, in-layer, 28 MPa. Fix: peak at (135, 104, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### thumb_metacarpal (PETG), min SF 0.05, MUST FIX (primary case under 2)

- ball 150 g 9 m/s [impact]: SF 0.05, in-layer, 533 MPa. Fix: peak at (131, 106, 21) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- thumb_mcp bearing across [bending]: SF 0.25, in-layer, 106 MPa. Fix: pin bearing at (131, 106, 21) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon epl 138 N (home) [primary]: SF 0.31, in-layer, 101 MPa. Fix: peak at (135, 148, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (power_grasp) [primary]: SF 0.32, in-layer, 98 MPa. Fix: peak at (135, 148, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 138 N (power_grasp) [primary]: SF 0.61, in-layer, 41 MPa. Fix: peak at (131, 106, 21) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 138 N (home) [primary]: SF 0.76, in-layer, 33 MPa. Fix: peak at (131, 106, 21) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 138 N (power_grasp) [primary]: SF 0.95, in-layer, 47 MPa. Fix: peak at (122, 106, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 138 N (power_grasp) [primary]: SF 1.26, in-layer, 34 MPa. Fix: peak at (131, 105, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 138 N (home) [primary]: SF 1.27, in-layer, 36 MPa. Fix: peak at (122, 106, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 138 N (home) [primary]: SF 1.31, in-layer, 33 MPa. Fix: peak at (128, 109, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.42, in-layer, 20 MPa. Fix: peak at (131, 106, 21) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_proximal (PETG), min SF 0.05, MUST FIX (primary case under 2)

- ball 150 g 9 m/s [impact]: SF 0.05, in-layer, 834 MPa. Fix: peak at (133, 113, 17) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_little 69 N (power_grasp) [primary]: SF 0.25, in-layer, 178 MPa. Fix: peak at (133, 113, 17) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- little_pip bearing across [bending]: SF 0.26, in-layer, 173 MPa. Fix: pin bearing at (133, 113, 17) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon fdp_little 138 N (power_grasp) [primary]: SF 0.43, in-layer, 104 MPa. Fix: peak at (133, 113, 17) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 138 N (home) [primary]: SF 1.10, in-layer, 41 MPa. Fix: peak at (133, 113, 17) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.44, in-layer, 31 MPa. Fix: peak at (133, 113, 17) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_proximal (PETG), min SF 0.06, MUST FIX (primary case under 2)

- ball 150 g 9 m/s [impact]: SF 0.06, in-layer, 482 MPa. Fix: peak at (130, 104, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_middle 69 N (power_grasp) [primary]: SF 0.24, in-layer, 109 MPa. Fix: peak at (130, 104, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- middle_pip bearing across [bending]: SF 0.26, in-layer, 104 MPa. Fix: pin bearing at (130, 104, 20) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon fdp_middle 138 N (power_grasp) [primary]: SF 0.36, in-layer, 76 MPa. Fix: peak at (130, 104, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 34 N (power_grasp) [primary]: SF 0.45, in-layer, 100 MPa. Fix: peak at (136, 107, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 34 N (home) [primary]: SF 0.94, in-layer, 48 MPa. Fix: peak at (136, 107, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 138 N (home) [primary]: SF 1.02, in-layer, 25 MPa. Fix: peak at (130, 104, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.53, in-layer, 18 MPa. Fix: peak at (130, 104, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### index_proximal (PETG), min SF 0.07, MUST FIX (primary case under 2)

- ball 150 g 9 m/s [impact]: SF 0.07, in-layer, 521 MPa. Fix: peak at (130, 105, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_index 69 N (power_grasp) [primary]: SF 0.28, in-layer, 111 MPa. Fix: peak at (130, 105, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- index_pip bearing across [bending]: SF 0.30, in-layer, 107 MPa. Fix: pin bearing at (130, 105, 20) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon edc 34 N (power_grasp) [primary]: SF 0.37, in-layer, 123 MPa. Fix: peak at (135, 109, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 138 N (power_grasp) [primary]: SF 0.41, in-layer, 76 MPa. Fix: peak at (130, 105, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 34 N (home) [primary]: SF 0.76, in-layer, 60 MPa. Fix: peak at (135, 109, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 138 N (home) [primary]: SF 1.15, in-layer, 29 MPa. Fix: peak at (130, 105, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_index 69 N (home) [primary]: SF 1.64, interlayer, 10 MPa. Fix: layers open at (132, 148, 11) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- press 20 N [bending]: SF 1.76, in-layer, 20 MPa. Fix: peak at (130, 105, 20) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### ring_proximal (PETG), min SF 0.07, MUST FIX (primary case under 2)

- ball 150 g 9 m/s [impact]: SF 0.07, in-layer, 573 MPa. Fix: peak at (125, 106, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_ring 69 N (power_grasp) [primary]: SF 0.28, in-layer, 129 MPa. Fix: peak at (125, 106, 19) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ring_pip bearing across [bending]: SF 0.30, in-layer, 123 MPa. Fix: pin bearing at (125, 106, 19) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon fdp_ring 138 N (power_grasp) [primary]: SF 0.46, in-layer, 87 MPa. Fix: peak at (125, 106, 19) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_ring 138 N (home) [primary]: SF 1.21, in-layer, 29 MPa. Fix: peak at (125, 106, 19) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_ring 69 N (home) [primary]: SF 1.65, interlayer, 9 MPa. Fix: layers open at (133, 149, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- press 20 N [bending]: SF 1.73, in-layer, 21 MPa. Fix: peak at (125, 106, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### forearm_frame (PETG), min SF 0.10, MUST FIX (primary case under 2)

- tendon wdv_radial 129 N (home) [primary]: SF 0.10, in-layer, 322 MPa. Fix: peak at (152, 158, 62) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_radial 129 N (power_grasp) [primary]: SF 0.10, in-layer, 322 MPa. Fix: peak at (152, 158, 62) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_ulnar 129 N (home) [primary]: SF 0.13, in-layer, 241 MPa. Fix: peak at (152, 158, 62) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wdv_ulnar 129 N (power_grasp) [primary]: SF 0.13, in-layer, 241 MPa. Fix: peak at (152, 158, 62) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 138 N (home) [primary]: SF 0.14, in-layer, 291 MPa. Fix: peak at (98, 155, 62) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 138 N (power_grasp) [primary]: SF 0.14, in-layer, 291 MPa. Fix: peak at (98, 155, 62) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_extensor 129 N (home) [primary]: SF 0.14, in-layer, 232 MPa. Fix: peak at (159, 104, 63) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_extensor 129 N (power_grasp) [primary]: SF 0.14, in-layer, 232 MPa. Fix: peak at (159, 104, 63) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_7 preload [primary]: SF 0.22, in-layer, 203 MPa. Fix: peak at (136, 162, 83) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_5 preload [primary]: SF 0.25, in-layer, 181 MPa. Fix: peak at (128, 164, 37) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- screw_forearm_frame_8 preload [primary]: SF 0.40, in-layer, 83 MPa. Fix: peak at (104, 109, 139) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 138 N (home) [primary]: SF 0.47, in-layer, 95 MPa. Fix: peak at (103, 145, 152) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 138 N (power_grasp) [primary]: SF 0.47, in-layer, 95 MPa. Fix: peak at (103, 145, 152) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 138 N (home) [primary]: SF 0.53, interlayer, 56 MPa. Fix: layers open at (148, 109, 154) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fpl 138 N (power_grasp) [primary]: SF 0.53, interlayer, 56 MPa. Fix: layers open at (148, 109, 154) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_6 preload [primary]: SF 0.53, in-layer, 63 MPa. Fix: peak at (150, 109, 139) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 138 N (home) [primary]: SF 0.85, in-layer, 35 MPa. Fix: peak at (104, 111, 162) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 138 N (power_grasp) [primary]: SF 0.85, in-layer, 35 MPa. Fix: peak at (104, 111, 162) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 138 N (home) [primary]: SF 0.91, in-layer, 50 MPa. Fix: peak at (150, 145, 168) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 138 N (power_grasp) [primary]: SF 0.91, in-layer, 50 MPa. Fix: peak at (150, 145, 168) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 138 N (home) [primary]: SF 1.04, in-layer, 43 MPa. Fix: peak at (147, 109, 166) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 138 N (power_grasp) [primary]: SF 1.04, in-layer, 43 MPa. Fix: peak at (147, 109, 166) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 138 N (home) [primary]: SF 1.05, interlayer, 42 MPa. Fix: layers open at (109, 109, 166) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fdp_middle 138 N (power_grasp) [primary]: SF 1.05, interlayer, 42 MPa. Fix: layers open at (109, 109, 166) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- screw_forearm_frame_9 preload [primary]: SF 1.08, interlayer, 37 MPa. Fix: layers open at (130, 94, 34) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- wrist_flex bearing across [bending]: SF 1.11, interlayer, 18 MPa. Fix: layers open at (144, 135, 206) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- insert_m3_sleeve_2 preload [primary]: SF 1.17, in-layer, 30 MPa. Fix: peak at (131, 90, 12) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- insert_m3_sleeve_1 preload [primary]: SF 1.49, in-layer, 18 MPa. Fix: peak at (126, 166, 13) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (home) [primary]: SF 1.61, in-layer, 27 MPa. Fix: peak at (145, 148, 164) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (power_grasp) [primary]: SF 1.61, in-layer, 27 MPa. Fix: peak at (145, 148, 164) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### thumb_proximal (PETG), min SF 0.10, MUST FIX (primary case under 2)

- ball 150 g 9 m/s [impact]: SF 0.10, in-layer, 231 MPa. Fix: peak at (125, 110, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- thumb_ip bearing across [bending]: SF 0.49, in-layer, 48 MPa. Fix: pin bearing at (125, 110, 2) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon fpl 138 N (power_grasp) [primary]: SF 0.88, in-layer, 31 MPa. Fix: peak at (131, 111, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (home) [primary]: SF 1.11, in-layer, 19 MPa. Fix: peak at (135, 117, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (power_grasp) [primary]: SF 1.14, in-layer, 36 MPa. Fix: peak at (135, 114, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_middle (PETG), min SF 0.10, MUST FIX (primary case under 2)

- tendon edc 34 N (power_grasp) [primary]: SF 0.10, in-layer, 427 MPa. Fix: peak at (134, 119, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 34 N (home) [primary]: SF 0.19, in-layer, 234 MPa. Fix: peak at (134, 119, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball tennis 58 g 9 m/s [impact]: SF 0.25, interlayer, 122 MPa. Fix: layers open at (122, 134, 9) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- little_dip bearing across [bending]: SF 0.64, in-layer, 40 MPa. Fix: pin bearing at (125, 117, 14) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon fdp_little 138 N (power_grasp) [primary]: SF 0.70, in-layer, 64 MPa. Fix: peak at (122, 134, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### thenar_pad (TPU 95A), min SF 0.22, REVIEW (only conservative bending or impact cases under 2)

- ball 150 g 9 m/s [impact]: SF 0.22, in-layer, 25 MPa. Fix: peak at (141, 116, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.85, in-layer, 4 MPa. Fix: peak at (140, 114, 0) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_distal (PETG), min SF 0.24, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.24, in-layer, 187 MPa. Fix: peak at (126, 129, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.29, in-layer, 157 MPa. Fix: peak at (126, 129, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 138 N (home) [primary]: SF 0.66, in-layer, 38 MPa. Fix: peak at (125, 119, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_middle 138 N (power_grasp) [primary]: SF 0.70, in-layer, 64 MPa. Fix: peak at (121, 121, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_middle 69 N (power_grasp) [primary]: SF 0.85, interlayer, 18 MPa. Fix: layers open at (125, 120, 9) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon orl_middle 69 N (home) [primary]: SF 1.57, in-layer, 11 MPa. Fix: peak at (125, 119, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.89, in-layer, 24 MPa. Fix: peak at (126, 129, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### ring_distal (PETG), min SF 0.25, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.25, in-layer, 93 MPa. Fix: peak at (131, 120, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.31, in-layer, 76 MPa. Fix: peak at (131, 120, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_ring 138 N (power_grasp) [primary]: SF 0.63, in-layer, 71 MPa. Fix: peak at (122, 122, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_ring 138 N (home) [primary]: SF 0.64, in-layer, 42 MPa. Fix: peak at (125, 128, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_ring 69 N (power_grasp) [primary]: SF 0.79, interlayer, 19 MPa. Fix: layers open at (125, 120, 8) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon orl_ring 69 N (home) [primary]: SF 1.59, in-layer, 14 MPa. Fix: peak at (131, 120, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_distal (PETG), min SF 0.27, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.27, in-layer, 70 MPa. Fix: peak at (127, 130, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.32, in-layer, 60 MPa. Fix: peak at (127, 130, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 138 N (power_grasp) [primary]: SF 0.41, in-layer, 72 MPa. Fix: peak at (125, 130, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_little 138 N (home) [primary]: SF 0.41, in-layer, 58 MPa. Fix: peak at (125, 130, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_little 69 N (power_grasp) [primary]: SF 1.06, interlayer, 17 MPa. Fix: layers open at (125, 122, 8) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon orl_little 69 N (home) [primary]: SF 1.71, in-layer, 15 MPa. Fix: peak at (125, 122, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_middle (PETG), min SF 0.28, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.28, in-layer, 100 MPa. Fix: peak at (125, 112, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- middle_dip bearing across [bending]: SF 0.47, in-layer, 55 MPa. Fix: pin bearing at (125, 112, 2) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon fdp_middle 138 N (power_grasp) [primary]: SF 0.75, in-layer, 46 MPa. Fix: peak at (125, 112, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 34 N (power_grasp) [primary]: SF 0.84, interlayer, 46 MPa. Fix: layers open at (134, 114, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon edc 34 N (home) [primary]: SF 1.63, interlayer, 21 MPa. Fix: layers open at (134, 113, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### thumb_distal (PETG), min SF 0.28, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.28, in-layer, 105 MPa. Fix: peak at (127, 126, 15) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (power_grasp) [primary]: SF 0.34, in-layer, 133 MPa. Fix: peak at (135, 120, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.34, in-layer, 85 MPa. Fix: peak at (127, 126, 15) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (home) [primary]: SF 0.48, in-layer, 94 MPa. Fix: peak at (135, 120, 10) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 138 N (home) [primary]: SF 0.51, in-layer, 89 MPa. Fix: peak at (122, 124, 15) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 138 N (power_grasp) [primary]: SF 0.51, in-layer, 89 MPa. Fix: peak at (122, 124, 15) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### index_distal (PETG), min SF 0.30, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.30, in-layer, 133 MPa. Fix: peak at (127, 123, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 0.36, in-layer, 112 MPa. Fix: peak at (127, 123, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 138 N (home) [primary]: SF 0.69, in-layer, 39 MPa. Fix: peak at (125, 120, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 138 N (power_grasp) [primary]: SF 0.75, in-layer, 60 MPa. Fix: peak at (121, 122, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon orl_index 69 N (power_grasp) [primary]: SF 0.91, interlayer, 17 MPa. Fix: layers open at (125, 121, 9) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon orl_index 69 N (home) [primary]: SF 1.60, in-layer, 12 MPa. Fix: peak at (125, 120, 9) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### ring_middle (PETG), min SF 0.31, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.31, in-layer, 121 MPa. Fix: peak at (125, 113, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon edc 34 N (power_grasp) [primary]: SF 0.34, interlayer, 91 MPa. Fix: layers open at (134, 114, 9) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- ring_dip bearing across [bending]: SF 0.46, in-layer, 64 MPa. Fix: pin bearing at (125, 113, 16) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon edc 34 N (home) [primary]: SF 0.68, interlayer, 44 MPa. Fix: layers open at (134, 114, 9) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fdp_ring 138 N (power_grasp) [primary]: SF 0.69, in-layer, 65 MPa. Fix: peak at (122, 138, 11) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### carpus (PETG), min SF 0.31, MUST FIX (primary case under 2)

- tendon epl 138 N (power_grasp) [primary]: SF 0.31, in-layer, 143 MPa. Fix: peak at (139, 145, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon epl 138 N (home) [primary]: SF 0.39, in-layer, 115 MPa. Fix: peak at (139, 145, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fpl 138 N (home) [primary]: SF 0.64, in-layer, 70 MPa. Fix: peak at (138, 118, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- wrist_dev bearing along [primary]: SF 0.65, interlayer, 5 MPa. Fix: layers open at (128, 129, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fpl 138 N (power_grasp) [primary]: SF 0.67, in-layer, 67 MPa. Fix: peak at (138, 118, 8) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- wrist_dev bearing across [bending]: SF 0.88, interlayer, 6 MPa. Fix: layers open at (129, 128, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wfx_extensor 129 N (home) [primary]: SF 0.92, interlayer, 24 MPa. Fix: layers open at (120, 131, 7) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon wfx_extensor 129 N (power_grasp) [primary]: SF 0.93, interlayer, 23 MPa. Fix: layers open at (120, 131, 7) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### index_middle (PETG), min SF 0.35, MUST FIX (primary case under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.35, in-layer, 78 MPa. Fix: peak at (125, 116, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- index_dip bearing across [bending]: SF 0.55, in-layer, 42 MPa. Fix: pin bearing at (125, 115, 17) mm: add wall round the pin bore (at least 1.5 x bore diameter of material each side), or a wider boss / longer seat.
- tendon edc 34 N (power_grasp) [primary]: SF 0.61, interlayer, 53 MPa. Fix: layers open at (134, 117, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon fdp_index 138 N (power_grasp) [primary]: SF 0.90, interlayer, 49 MPa. Fix: layers open at (121, 136, 11) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).
- tendon edc 34 N (home) [primary]: SF 1.22, interlayer, 27 MPa. Fix: layers open at (134, 117, 10) mm: the part is loaded across its layers; rotate it on the bed so the load runs along the layers, or thicken the section there (interlayer strength is 0.6 of in-layer).

### ring_tip_pad (TPU 95A), min SF 0.57, REVIEW (only conservative bending or impact cases under 2)

- fall 1 m on the fingertips [impact]: SF 0.57, in-layer, 12 MPa. Fix: peak at (134, 124, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball tennis 58 g 9 m/s [impact]: SF 0.99, in-layer, 7 MPa. Fix: peak at (134, 124, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.77, in-layer, 3 MPa. Fix: peak at (134, 124, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### middle_tip_pad (TPU 95A), min SF 0.58, REVIEW (only conservative bending or impact cases under 2)

- fall 1 m on the fingertips [impact]: SF 0.58, in-layer, 12 MPa. Fix: peak at (123, 123, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball tennis 58 g 9 m/s [impact]: SF 0.98, in-layer, 7 MPa. Fix: peak at (122, 124, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.81, in-layer, 3 MPa. Fix: peak at (122, 123, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### little_tip_pad (TPU 95A), min SF 0.98, REVIEW (only conservative bending or impact cases under 2)

- ball tennis 58 g 9 m/s [impact]: SF 0.98, in-layer, 5 MPa. Fix: peak at (133, 129, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 1.16, in-layer, 6 MPa. Fix: peak at (133, 132, 2) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### index_tip_pad (TPU 95A), min SF 1.00, REVIEW (only conservative bending or impact cases under 2)

- fall 1 m on the fingertips [impact]: SF 1.00, in-layer, 6 MPa. Fix: peak at (134, 133, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- ball tennis 58 g 9 m/s [impact]: SF 1.16, in-layer, 5 MPa. Fix: peak at (134, 133, 3) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### thumb_tip_pad (TPU 95A), min SF 1.05, REVIEW (only conservative bending or impact cases under 2)

- ball tennis 58 g 9 m/s [impact]: SF 1.05, in-layer, 4 MPa. Fix: peak at (124, 121, 6) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- fall 1 m on the fingertips [impact]: SF 1.05, in-layer, 4 MPa. Fix: peak at (125, 120, 7) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### spool_pro_coupler (PETG), min SF 1.60, MUST FIX (primary case under 2)

- pronation torque at stall 1.8 N m [primary]: SF 1.60, in-layer, 28 MPa. Fix: torque at (130, 128, 0) mm: deepen the section that carries the joint torque, add a key or flat on the shaft seat, fillet the root.

### spool_single (PETG), min SF 1.64, MUST FIX (primary case under 2)

- tendon fdp_index 138 N (home) [primary]: SF 1.64, in-layer, 27 MPa. Fix: peak at (120, 130, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon fdp_index 138 N (power_grasp) [primary]: SF 1.64, in-layer, 27 MPa. Fix: peak at (120, 130, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### spool_wrist (PETG), min SF 1.71, MUST FIX (primary case under 2)

- tendon wfx_flexor 129 N (home) [primary]: SF 1.71, in-layer, 26 MPa. Fix: peak at (130, 122, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_flexor 129 N (power_grasp) [primary]: SF 1.71, in-layer, 26 MPa. Fix: peak at (130, 122, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- press 20 N [bending]: SF 1.73, in-layer, 26 MPa. Fix: peak at (132, 132, 1) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_extensor 129 N (home) [primary]: SF 1.91, in-layer, 24 MPa. Fix: peak at (131, 133, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon wfx_extensor 129 N (power_grasp) [primary]: SF 1.91, in-layer, 24 MPa. Fix: peak at (131, 133, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

### spool_loop (PETG), min SF 1.82, MUST FIX (primary case under 2)

- tendon opp_reposition 138 N (home) [primary]: SF 1.82, in-layer, 25 MPa. Fix: peak at (122, 134, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_reposition 138 N (power_grasp) [primary]: SF 1.82, in-layer, 25 MPa. Fix: peak at (122, 134, 4) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 138 N (home) [primary]: SF 1.97, in-layer, 23 MPa. Fix: peak at (135, 133, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.
- tendon opp_opponens 138 N (power_grasp) [primary]: SF 1.97, in-layer, 23 MPa. Fix: peak at (135, 133, 5) mm: thicken or fillet the root there; a TPU pad or shell over it spreads the hit.

