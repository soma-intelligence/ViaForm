# Every case under SF 2, with its sized change

From ViaForm's own stress tests (`viaform-fea --auto --json`, see README.md in this folder), run
on the CAD CANDIDATE `docs/handkit/cad/assembly.json` sha256
`7e0462dd4bfbd33219c7a5ce5f567e490d26bbf871b505aea738e25b9731b727` (parts read from a copy of that export). Target: SF 2 on every case (SPEC 4T).
Load model VF-4: every tendon site loads its contact on the real surface (a cord bending at a
site is a pressure over the arc of a drum tangent to both legs and touching the surface; a
tendon end is its knot on a patch of the cord width), drums and bought pins as before, no
nearest-node fallback (a load that finds no surface fails its case as ill posed), screw
preload reacted on the clamped face.

How each change is sized: the local wall is the shape diameter of the STL at the critical
point (median chord over a 60 deg cone about the inward normal); a wall in bending is scaled by
sqrt(2 / SF), a bore wall or a boss by 2 / SF, a cord edge radius by 2 / SF (pressure T / (R w)).
These are first sizes to rerun, not a proof; where the scaling passes 4 mm more wall the line
says a wall alone does not reach SF 2. Locations are in the part's print frame (its STL), mm;
`candidate/<part>.png` rings the critical point.

### palm (PETG), min SF 0.03

- little_abd bearing across [bending]: SF 0.03, interlayer, 1202 MPa at (96, 156, 8), local wall 1.31 mm. Change: wall round the bore 1.3 mm: a wall alone does not reach SF 2 here (it would take 97.0 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.54, interlayer, 77 MPa at (146, 155, 3) at A1_mouth, local wall 3.37 mm. Change: wall 3.4 to 6.5 mm at the critical point, or a rib along the load; the load opens the layers: turn the part on the bed so it runs along them.
- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.59, in-layer, 40 MPa at (96, 151, 18) at A1_mouth, local wall 10.35 mm. Change: wall 10.3 mm: a wall alone does not reach SF 2 here (it would take 19.5 mm) at the critical point, or a rib along the load.
- tendon wdv_ulnar 129 N (home) [primary]: SF 0.64, in-layer, 35 MPa at (113, 113, 13) at palm_anchor, local wall 19.71 mm. Change: face under the knot 19.7 mm: a wall alone does not reach SF 2 here (it would take 35.0 mm); or a crimp seat with a washer.
- tendon fpl 131 N (power_grasp) [primary]: SF 0.69, interlayer, 17 MPa at (140, 123, 20) at thenar_channel, local wall 7.13 mm. Change: round the edge the cord turns on at thenar_channel to R 3.0 mm (now sharp: R 1.0, the cord radius); wall 7.1 mm: a wall alone does not reach SF 2 here (it would take 12.5 mm) under it; the load opens the layers: turn the part on the bed so it runs along them.
- ball 150 g 9 m/s [impact]: SF 0.69, in-layer, 39 MPa at (91, 159, 10), local wall 4.52 mm. Change: wall 4.5 to 8.0 mm at the critical point, or a rib along the load.
- tendon wdv_radial 129 N (power_grasp) [primary]: SF 0.89, in-layer, 42 MPa at (156, 109, 13) at palm_anchor, local wall 4.77 mm. Change: face under the knot 4.8 to 7.5 mm; or a crimp seat with a washer.
- tendon opp_opponens 139 N (home) [primary]: SF 1.09, in-layer, 13 MPa at (142, 133, 19) at redirect_pin, local wall 6.25 mm. Change: round the edge the cord turns on at redirect_pin to R 2.0 mm (now sharp: R 1.0, the cord radius); wall 6.3 to 8.5 mm under it.
- tendon tab_abductor 139 N (home) [primary]: SF 1.17, interlayer, 21 MPa at (138, 114, 9) at tab_channel, local wall 11.47 mm. Change: round the edge the cord turns on at tab_channel to R 2.0 mm (now sharp: R 1.0, the cord radius); wall 11.5 to 15.0 mm under it; the load opens the layers: turn the part on the bed so it runs along them.
- tendon tab_abductor 139 N (power_grasp) [primary]: SF 1.19, in-layer, 22 MPa at (144, 112, 5) at radial_entry, local wall 7.97 mm. Change: wall 8.0 to 10.5 mm at the critical point, or a rib along the load.
- tendon opp_reposition 139 N (power_grasp) [primary]: SF 1.25, in-layer, 20 MPa at (154, 111, 11) at radial_entry, local wall 4.33 mm. Change: wall 4.3 to 5.5 mm at the critical point, or a rib along the load.
- tendon tab_adductor 139 N (power_grasp) [primary]: SF 1.36, in-layer, 26 MPa at (151, 110, 4) at radial_entry, local wall 5.70 mm. Change: wall 5.7 to 7.0 mm at the critical point, or a rib along the load.
- tendon epl 139 N (power_grasp) [primary]: SF 1.53, in-layer, 22 MPa at (149, 110, 5) at dorsal_entry, local wall 5.88 mm. Change: wall 5.9 to 7.0 mm at the critical point, or a rib along the load.
- tendon tab_adductor 139 N (home) [primary]: SF 1.59, in-layer, 24 MPa at (155, 110, 7) at tab_redirect, local wall 4.55 mm. Change: wall 4.6 to 5.5 mm at the critical point, or a rib along the load.
- tendon fdp_middle 131 N (home) [primary]: SF 1.72, in-layer, 12 MPa at (136, 115, 13) at tunnel_exit, local wall 18.49 mm. Change: wall 18.5 to 20.0 mm at the critical point, or a rib along the load.
- tendon fdp_little 131 N (home) [primary]: SF 1.86, in-layer, 14 MPa at (127, 116, 19) at tunnel_exit, local wall 4.15 mm. Change: wall 4.1 to 4.5 mm at the critical point, or a rib along the load.
- thumb_cmc_abd bearing along: ILL POSED, not judged (rigid rotation).
- thumb_cmc_abd bearing across: ILL POSED, not judged (rigid rotation).
- little_abd bearing along: ILL POSED, not judged (a load has no place on the part (bearing load 1 finds no wall facing it)).

### joint_forearm_frame_on_forearm_frame_elbow (PETG), min SF 0.13

- tendon fdp_ring 131 N (home) [primary]: SF 0.13, in-layer, 347 MPa at (109, 144, 161) at fdp_ring_lane_end, local wall 1.55 mm. Change: round the edge the cord turns on at fdp_ring_lane_end to R 6.0 mm (now sharp: R 1.0, the cord radius); wall 1.5 mm: a wall alone does not reach SF 2 here (it would take 6.5 mm) under it; or a steel eyelet or sleeve at the site.
- tendon opp_opponens 139 N (power_grasp) [primary]: SF 0.19, in-layer, 238 MPa at (109, 144, 161) at opp_opponens_lane_2, local wall 1.55 mm. Change: wall 1.5 to 5.5 mm at the critical point, or a rib along the load; or a steel eyelet or sleeve at opp_opponens_lane_2.
- tendon fpl 131 N (home) [primary]: SF 0.21, interlayer, 117 MPa at (148, 111, 160) at fpl_lane_2, local wall 2.09 mm. Change: round the edge the cord turns on at fpl_lane_2 to R 6.0 mm (now sharp: R 1.0, the cord radius); wall 2.1 mm: a wall alone does not reach SF 2 here (it would take 6.5 mm) under it; or a steel eyelet or sleeve at the site; the load opens the layers: turn the part on the bed so it runs along them.
- tendon opp_reposition 139 N (power_grasp) [primary]: SF 0.26, in-layer, 176 MPa at (109, 144, 161) at opp_reposition_idler, local wall 1.55 mm. Change: wall round the bore 1.5 mm: a wall alone does not reach SF 2 here (it would take 12.5 mm); or a pressed bronze or steel bushing.
- tendon fdp_index 131 N (home) [primary]: SF 0.34, in-layer, 83 MPa at (154, 104, 107) at fdp_index_lane_1, local wall 4.27 mm. Change: round the edge the cord turns on at fdp_index_lane_1 to R 6.0 mm (now sharp: R 1.0, the cord radius); wall 4.3 mm: a wall alone does not reach SF 2 here (it would take 10.5 mm) under it; or a steel eyelet or sleeve at the site.
- tendon tab_adductor 139 N (power_grasp) [primary]: SF 0.40, in-layer, 112 MPa at (109, 144, 162) at tab_adductor_lane_end, local wall 1.43 mm. Change: wall 1.4 to 3.5 mm at the critical point, or a rib along the load; or a steel eyelet or sleeve at tab_adductor_lane_end.
- tendon wfx_extensor 129 N (home) [primary]: SF 0.42, interlayer, 53 MPa at (147, 112, 164) at wfx_extensor_lane_end, local wall 2.18 mm. Change: wall 2.2 to 5.0 mm at the critical point, or a rib along the load; or a steel eyelet or sleeve at wfx_extensor_lane_end; the load opens the layers: turn the part on the bed so it runs along them.
- tendon fdp_little 131 N (home) [primary]: SF 0.51, in-layer, 85 MPa at (104, 112, 165) at fdp_little_lane_end, local wall 2.98 mm. Change: round the edge the cord turns on at fdp_little_lane_end to R 4.0 mm (now sharp: R 1.0, the cord radius); wall 3.0 to 6.0 mm under it.
- tendon wfx_flexor 129 N (home) [primary]: SF 0.55, in-layer, 82 MPa at (145, 98, 56) at wfx_flexor_idler, local wall 1.08 mm. Change: wall round the bore 1.1 to 4.0 mm; or a pressed bronze or steel bushing.
- screw_forearm_frame_elbow_2 preload [primary]: SF 0.55, in-layer, 16 MPa at (128, 128, -47) at screw_forearm_frame_elbow_2, local wall n/a mm. Change: or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 83 N of preload (from 300) in the torque spec.
- tendon epl 139 N (home) [primary]: SF 0.56, interlayer, 69 MPa at (143, 146, 162) at epl_lane_end, local wall 2.13 mm. Change: wall 2.1 to 4.5 mm at the critical point, or a rib along the load; the load opens the layers: turn the part on the bed so it runs along them.
- tendon edc 139 N (home) [primary]: SF 0.58, in-layer, 49 MPa at (98, 154, 55) at edc_lane_0, local wall 3.80 mm. Change: round the edge the cord turns on at edc_lane_0 to R 3.5 mm (now sharp: R 1.0, the cord radius); wall 3.8 to 7.5 mm under it.
- tendon fdp_middle 131 N (home) [primary]: SF 0.83, interlayer, 50 MPa at (110, 111, 103) at fdp_middle_idler, local wall 1.98 mm. Change: wall round the bore 2.0 to 5.0 mm; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon wdv_ulnar 129 N (power_grasp) [primary]: SF 0.93, interlayer, 47 MPa at (143, 146, 165) at wdv_ulnar_lane_end, local wall 0.95 mm. Change: wall 0.9 to 1.5 mm at the critical point, or a rib along the load; the load opens the layers: turn the part on the bed so it runs along them.
- tendon tab_abductor 139 N (home) [primary]: SF 1.03, interlayer, 36 MPa at (150, 150, -4) at tab_abductor_idler, local wall 2.89 mm. Change: wall round the bore 2.9 to 6.0 mm; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon wdv_radial 129 N (home) [primary]: SF 1.24, in-layer, 30 MPa at (159, 147, 55) at wdv_radial_idler, local wall 3.59 mm. Change: wall round the bore 3.6 to 6.0 mm; or a pressed bronze or steel bushing.
- insert_m3_sleeve_1 preload [primary]: SF 1.43, in-layer, 12 MPa at (129, 161, -47) at insert_m3_sleeve_1, local wall n/a mm. Change: or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 214 N of preload (from 300) in the torque spec.
- screw_forearm_frame_elbow_6 preload [primary]: SF 1.86, in-layer, 22 MPa at (159, 104, 2) at screw_forearm_frame_elbow_6, local wall 0.41 mm. Change: the boss is open on 62 % of its turn (the hole or its counterbore, 7.6 mm across, breaks into a pocket or the outside; 0.2 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 12.6 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 280 N of preload (from 300) in the torque spec.

### forearm_frame (PETG), min SF 0.14

- tendon opp_opponens 139 N (home) [primary]: SF 0.14, in-layer, 319 MPa at (110, 143, 161) at opp_opponens_lane_2, local wall 1.82 mm. Change: wall 1.8 mm: a wall alone does not reach SF 2 here (it would take 7.0 mm) at the critical point, or a rib along the load; or a steel eyelet or sleeve at opp_opponens_lane_2.
- tendon fdp_ring 131 N (home) [primary]: SF 0.18, interlayer, 254 MPa at (112, 147, 163) at fdp_ring_lane_end, local wall 1.02 mm. Change: wall 1.0 to 3.5 mm at the critical point, or a rib along the load; or a steel eyelet or sleeve at fdp_ring_lane_end; the load opens the layers: turn the part on the bed so it runs along them.
- tendon opp_reposition 139 N (home) [primary]: SF 0.21, interlayer, 199 MPa at (109, 144, 160) at opp_reposition_idler, local wall 1.53 mm. Change: wall round the bore 1.5 mm: a wall alone does not reach SF 2 here (it would take 15.0 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- screw_forearm_frame_elbow_5 preload [primary]: SF 0.22, in-layer, 206 MPa at (98, 103, 1) at screw_forearm_frame_elbow_5, local wall 0.94 mm. Change: the boss is open on 67 % of its turn (the hole or its counterbore, 7.7 mm across, breaks into a pocket or the outside; 0.1 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 12.7 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 33 N of preload (from 300) in the torque spec.
- screw_forearm_frame_elbow_6 preload [primary]: SF 0.23, interlayer, 182 MPa at (156, 103, 0) at screw_forearm_frame_elbow_6, local wall 2.03 mm. Change: the boss is open on 62 % of its turn (the hole or its counterbore, 7.6 mm across, breaks into a pocket or the outside; 0.2 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 12.6 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 35 N of preload (from 300) in the torque spec; the load opens the layers: turn the part on the bed so it runs along them.
- screw_forearm_frame_elbow_3 preload [primary]: SF 0.29, in-layer, 157 MPa at (162, 148, 1) at screw_forearm_frame_elbow_3, local wall 1.75 mm. Change: the boss is open on 71 % of its turn (the hole or its counterbore, 7.7 mm across, breaks into a pocket or the outside; 0.1 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 12.7 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 43 N of preload (from 300) in the torque spec.
- screw_forearm_frame_elbow_4 preload [primary]: SF 0.29, in-layer, 156 MPa at (94, 148, 1) at screw_forearm_frame_elbow_4, local wall 1.57 mm. Change: the boss is open on 62 % of its turn (the hole or its counterbore, 7.7 mm across, breaks into a pocket or the outside; 0.1 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 12.7 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 43 N of preload (from 300) in the torque spec.
- tendon fpl 131 N (home) [primary]: SF 0.29, interlayer, 92 MPa at (148, 111, 160) at fpl_lane_2, local wall 0.71 mm. Change: round the edge the cord turns on at fpl_lane_2 to R 6.0 mm (now sharp: R 1.0, the cord radius); wall 0.7 to 2.0 mm under it; or a steel eyelet or sleeve at the site; the load opens the layers: turn the part on the bed so it runs along them.
- tendon fdp_index 131 N (home) [primary]: SF 0.35, in-layer, 130 MPa at (146, 110, 167) at fdp_index_lane_end, local wall 2.67 mm. Change: round the edge the cord turns on at fdp_index_lane_end to R 6.0 mm (now sharp: R 1.0, the cord radius); wall 2.7 to 6.5 mm under it; or a steel eyelet or sleeve at the site.
- tendon wfx_extensor 129 N (power_grasp) [primary]: SF 0.50, interlayer, 76 MPa at (152, 112, 155) at wfx_extensor_lane_end, local wall 1.59 mm. Change: wall 1.6 to 3.5 mm at the critical point, or a rib along the load; or a steel eyelet or sleeve at wfx_extensor_lane_end; the load opens the layers: turn the part on the bed so it runs along them.
- tendon epl 139 N (home) [primary]: SF 0.61, interlayer, 70 MPa at (143, 146, 160) at epl_lane_end, local wall 2.17 mm. Change: wall 2.2 to 4.0 mm at the critical point, or a rib along the load; the load opens the layers: turn the part on the bed so it runs along them.
- tendon fdp_little 131 N (home) [primary]: SF 0.73, interlayer, 57 MPa at (110, 112, 41) at fdp_little_idler, local wall 3.85 mm. Change: wall round the bore 3.9 mm: a wall alone does not reach SF 2 here (it would take 11.0 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon fdp_middle 131 N (home) [primary]: SF 0.76, interlayer, 44 MPa at (109, 110, 103) at fdp_middle_idler, local wall 3.59 mm. Change: wall round the bore 3.6 mm: a wall alone does not reach SF 2 here (it would take 9.5 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon wdv_ulnar 129 N (home) [primary]: SF 0.79, interlayer, 56 MPa at (145, 144, 41) at wdv_ulnar_idler, local wall 3.81 mm. Change: wall round the bore 3.8 mm: a wall alone does not reach SF 2 here (it would take 10.0 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon wfx_flexor 129 N (home) [primary]: SF 0.81, interlayer, 49 MPa at (144, 99, 51) at wfx_flexor_idler, local wall 1.97 mm. Change: wall round the bore 2.0 to 5.0 mm; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon tab_adductor 139 N (power_grasp) [primary]: SF 0.84, in-layer, 54 MPa at (108, 146, 165) at tab_adductor_lane_end, local wall 0.61 mm. Change: wall 0.6 to 1.5 mm at the critical point, or a rib along the load.
- tendon wdv_radial 129 N (power_grasp) [primary]: SF 0.86, interlayer, 44 MPa at (152, 141, 165) at wdv_radial_lane_end, local wall 0.86 mm. Change: wall 0.9 to 1.5 mm at the critical point, or a rib along the load; the load opens the layers: turn the part on the bed so it runs along them.
- tendon edc 139 N (home) [primary]: SF 0.93, in-layer, 48 MPa at (111, 149, 41) at edc_idler, local wall 2.27 mm. Change: wall round the bore 2.3 to 5.0 mm; or a pressed bronze or steel bushing.
- wrist_flex bearing across [bending]: SF 1.01, interlayer, 44 MPa at (148, 145, 157), local wall 1.96 mm. Change: wall round the bore 2.0 to 4.0 mm; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- wrist_flex bearing along: ILL POSED, not judged (a load has no place on the part (bearing load 1 finds no wall facing it)).

### middle_distal (PETG), min SF 0.22

- ball tennis 58 g 9 m/s [impact]: SF 0.22, in-layer, 204 MPa at (126, 129, 8), local wall 0.46 mm. Change: a sliver 0.5 mm thick at the critical point: fill it, 1.5 mm at least at the critical point, or a rib along the load.
- fall 1 m on the fingertips [impact]: SF 0.26, in-layer, 170 MPa at (126, 129, 8), local wall 0.46 mm. Change: a sliver 0.5 mm thick at the critical point: fill it, 1.5 mm at least at the critical point, or a rib along the load.
- tendon fdp_middle 131 N (power_grasp) [primary]: SF 0.55, in-layer, 29 MPa at (130, 117, 8) at insertion, local wall 4.25 mm. Change: face under the knot 4.2 mm: a wall alone does not reach SF 2 here (it would take 8.5 mm); or a crimp seat with a washer.
- tendon fdp_middle 131 N (home) [primary]: SF 0.77, in-layer, 30 MPa at (125, 119, 8) at insertion, local wall 4.15 mm. Change: face under the knot 4.2 to 7.0 mm; or a crimp seat with a washer.
- tendon orl_middle 69 N (power_grasp) [primary]: SF 0.94, interlayer, 15 MPa at (125, 119, 8) at dip_groove, local wall 4.75 mm. Change: face under the knot 4.8 to 7.0 mm; or a crimp seat with a washer; the load opens the layers: turn the part on the bed so it runs along them.
- press 20 N [bending]: SF 1.75, in-layer, 26 MPa at (126, 129, 8), local wall 0.46 mm. Change: a sliver 0.5 mm thick at the critical point: fill it, 1.5 mm at least at the critical point, or a rib along the load.

### little_distal (PETG), min SF 0.27

- ball tennis 58 g 9 m/s [impact]: SF 0.27, in-layer, 64 MPa at (126, 130, 7), local wall 3.93 mm. Change: wall 3.9 mm: a wall alone does not reach SF 2 here (it would take 11.0 mm) at the critical point, or a rib along the load.
- fall 1 m on the fingertips [impact]: SF 0.32, in-layer, 55 MPa at (126, 130, 7), local wall 3.93 mm. Change: wall 3.9 mm: a wall alone does not reach SF 2 here (it would take 10.0 mm) at the critical point, or a rib along the load.
- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.58, in-layer, 34 MPa at (130, 119, 7) at insertion, local wall 4.52 mm. Change: face under the knot 4.5 to 8.5 mm; or a crimp seat with a washer.
- tendon fdp_little 131 N (home) [primary]: SF 1.14, in-layer, 33 MPa at (125, 122, 6) at insertion, local wall 3.78 mm. Change: face under the knot 3.8 to 5.5 mm; or a crimp seat with a washer.
- tendon orl_little 69 N (power_grasp) [primary]: SF 1.30, interlayer, 14 MPa at (125, 122, 8) at dip_groove, local wall 3.25 mm. Change: face under the knot 3.2 to 4.5 mm; or a crimp seat with a washer; the load opens the layers: turn the part on the bed so it runs along them.

### index_distal (PETG), min SF 0.31

- ball tennis 58 g 9 m/s [impact]: SF 0.31, in-layer, 147 MPa at (126, 130, 8), local wall 0.15 mm. Change: a sliver 0.2 mm thick at the critical point: fill it, 1.5 mm at least at the critical point, or a rib along the load.
- fall 1 m on the fingertips [impact]: SF 0.36, in-layer, 124 MPa at (126, 130, 8), local wall 0.15 mm. Change: a sliver 0.2 mm thick at the critical point: fill it, 1.5 mm at least at the critical point, or a rib along the load.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.58, in-layer, 39 MPa at (129, 118, 9) at insertion, local wall 4.52 mm. Change: face under the knot 4.5 to 8.5 mm; or a crimp seat with a washer.
- tendon fdp_index 131 N (home) [primary]: SF 0.79, in-layer, 26 MPa at (125, 120, 9) at insertion, local wall 4.72 mm. Change: face under the knot 4.7 to 7.5 mm; or a crimp seat with a washer.
- tendon orl_index 69 N (power_grasp) [primary]: SF 1.01, interlayer, 14 MPa at (125, 121, 9) at dip_groove, local wall 4.51 mm. Change: face under the knot 4.5 to 6.5 mm; or a crimp seat with a washer; the load opens the layers: turn the part on the bed so it runs along them.

### ring_distal (PETG), min SF 0.31

- ball tennis 58 g 9 m/s [impact]: SF 0.31, in-layer, 66 MPa at (127, 128, 8), local wall 4.74 mm. Change: wall 4.7 mm: a wall alone does not reach SF 2 here (it would take 12.5 mm) at the critical point, or a rib along the load.
- fall 1 m on the fingertips [impact]: SF 0.37, in-layer, 54 MPa at (127, 128, 8), local wall 4.74 mm. Change: wall 4.7 mm: a wall alone does not reach SF 2 here (it would take 11.0 mm) at the critical point, or a rib along the load.
- tendon fdp_ring 131 N (power_grasp) [primary]: SF 0.54, in-layer, 33 MPa at (130, 118, 8) at insertion, local wall 4.36 mm. Change: face under the knot 4.4 mm: a wall alone does not reach SF 2 here (it would take 8.5 mm); or a crimp seat with a washer.
- tendon fdp_ring 131 N (home) [primary]: SF 0.80, in-layer, 24 MPa at (125, 120, 8) at insertion, local wall 4.55 mm. Change: face under the knot 4.6 to 7.5 mm; or a crimp seat with a washer.
- tendon orl_ring 69 N (power_grasp) [primary]: SF 0.87, interlayer, 16 MPa at (125, 120, 8) at dip_groove, local wall 4.61 mm. Change: face under the knot 4.6 to 7.0 mm; or a crimp seat with a washer; the load opens the layers: turn the part on the bed so it runs along them.

### thumb_metacarpal (PETG), min SF 0.31

- tendon fpl 131 N (home) [primary]: SF 0.31, in-layer, 147 MPa at (120, 109, 12) at mc_in, local wall 0.63 mm. Change: wall 0.6 to 2.0 mm at the critical point, or a rib along the load; or a steel eyelet or sleeve at mc_in.
- thumb_mcp bearing across [bending]: SF 0.34, in-layer, 134 MPa at (134, 116, 2), local wall 2.27 mm. Change: wall round the bore 2.3 mm: a wall alone does not reach SF 2 here (it would take 14.0 mm); or a pressed bronze or steel bushing.
- ball 150 g 9 m/s [impact]: SF 0.39, in-layer, 65 MPa at (127, 157, 10), local wall 4.58 mm. Change: wall 4.6 mm: a wall alone does not reach SF 2 here (it would take 10.5 mm) at the critical point, or a rib along the load.
- tendon epl 139 N (power_grasp) [primary]: SF 0.42, in-layer, 108 MPa at (137, 110, 11) at mc_in, local wall 0.97 mm. Change: round the edge the cord turns on at mc_in to R 5.0 mm (now sharp: R 1.0, the cord radius); wall 1.0 to 2.5 mm under it; or a steel eyelet or sleeve at the site.
- tendon opp_opponens 139 N (power_grasp) [primary]: SF 1.59, in-layer, 22 MPa at (126, 108, 3) at drum_anchor, local wall 4.30 mm. Change: face under the knot 4.3 to 5.0 mm; or a crimp seat with a washer.
- tendon opp_reposition 139 N (power_grasp) [primary]: SF 1.65, in-layer, 23 MPa at (131, 107, 3) at drum_anchor, local wall 3.92 mm. Change: face under the knot 3.9 to 4.5 mm; or a crimp seat with a washer.

### forearm_frame_elbow (PETG), min SF 0.32

- tendon tab_adductor 139 N (home) [primary]: SF 0.32, in-layer, 142 MPa at (105, 151, 64) at tab_adductor_lane_3, local wall 5.13 mm. Change: wall 5.1 mm: a wall alone does not reach SF 2 here (it would take 13.0 mm) at the critical point, or a rib along the load; or a steel eyelet or sleeve at tab_adductor_lane_3.
- screw_forearm_frame_elbow_2 preload [primary]: SF 0.53, in-layer, 40 MPa at (129, 131, 10) at screw_forearm_frame_elbow_2, local wall 1.66 mm. Change: the boss is open on 31 % of its turn (the hole or its counterbore, 11.2 mm across, breaks into a pocket or the outside; 2.0 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 16.2 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 80 N of preload (from 300) in the torque spec.
- tendon tab_abductor 139 N (home) [primary]: SF 0.63, interlayer, 48 MPa at (144, 152, 62) at tab_abductor_idler, local wall 0.18 mm. Change: a sliver 0.2 mm thick at the critical point: fill it, 1.5 mm at least; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- insert_m3_sleeve_2 preload [primary]: SF 1.29, interlayer, 17 MPa at (128, 94, 13) at insert_m3_sleeve_2, local wall 4.49 mm. Change: the boss is open on 79 % of its turn (the hole or its counterbore, 9.9 mm across, breaks into a pocket or the outside; 5.5 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 14.9 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 194 N of preload (from 300) in the torque spec; the load opens the layers: turn the part on the bed so it runs along them.
- insert_m3_sleeve_1 preload [primary]: SF 1.49, in-layer, 30 MPa at (128, 161, 13) at insert_m3_sleeve_1, local wall 5.09 mm. Change: the boss is open on 79 % of its turn (the hole or its counterbore, 8.3 mm across, breaks into a pocket or the outside; 2.3 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 13.3 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 224 N of preload (from 300) in the torque spec.

### middle_middle (PETG), min SF 0.32

- tendon fdp_middle 131 N (power_grasp) [primary]: SF 0.32, in-layer, 140 MPa at (122, 137, 10) at A4_out, local wall 3.03 mm. Change: round the edge the cord turns on at A4_out to R 6.0 mm (now sharp: R 1.0, the cord radius); wall 3.0 mm: a wall alone does not reach SF 2 here (it would take 8.0 mm) under it; or a steel eyelet or sleeve at the site.
- middle_dip bearing along [primary]: SF 0.68, interlayer, 20 MPa at (128, 122, 7), local wall 4.84 mm. Change: wall round the bore 4.8 mm: a wall alone does not reach SF 2 here (it would take 14.5 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- ball tennis 58 g 9 m/s [impact]: SF 1.25, in-layer, 24 MPa at (128, 147, 5), local wall 5.32 mm. Change: wall 5.3 to 7.0 mm at the critical point, or a rib along the load.
- middle_dip bearing across: ILL POSED, not judged (rigid rotation).

### thumb_distal (PETG), min SF 0.32

- ball tennis 58 g 9 m/s [impact]: SF 0.32, in-layer, 110 MPa at (127, 126, 15), local wall 5.44 mm. Change: wall 5.4 mm: a wall alone does not reach SF 2 here (it would take 14.0 mm) at the critical point, or a rib along the load.
- fall 1 m on the fingertips [impact]: SF 0.39, in-layer, 88 MPa at (127, 126, 15), local wall 5.44 mm. Change: wall 5.4 mm: a wall alone does not reach SF 2 here (it would take 12.5 mm) at the critical point, or a rib along the load.
- tendon fpl 131 N (home) [primary]: SF 0.58, in-layer, 77 MPa at (122, 124, 15) at insertion, local wall 0.37 mm. Change: a sliver 0.4 mm thick at the critical point: fill it, 1.5 mm at least; or a crimp seat with a washer.
- tendon epl 139 N (home) [primary]: SF 0.75, in-layer, 34 MPa at (133, 123, 11) at insertion, local wall 3.83 mm. Change: face under the knot 3.8 to 6.5 mm; or a crimp seat with a washer.
- tendon epl 139 N (power_grasp) [primary]: SF 0.83, in-layer, 54 MPa at (134, 119, 14) at insertion, local wall 1.17 mm. Change: face under the knot 1.2 to 2.0 mm; or a crimp seat with a washer.

### elbow_cap (PETG), min SF 0.36

- drop 1 m on the elbow cap [impact]: SF 0.36, in-layer, 99 MPa at (168, 123, 141), local wall 0.12 mm. Change: a sliver 0.1 mm thick at the critical point: fill it, 1.5 mm at least at the critical point, or a rib along the load.
- screw_elbow_cap_3 preload [primary]: SF 0.65, in-layer, 69 MPa at (82, 128, 2) at screw_elbow_cap_3, local wall 5.48 mm. Change: the boss is open on 71 % of its turn (the hole or its counterbore, 4.0 mm across, breaks into a pocket or the outside; 2.5 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 9.0 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 98 N of preload (from 300) in the torque spec.
- screw_elbow_cap_5 preload [primary]: SF 0.71, in-layer, 64 MPa at (128, 93, 2) at screw_elbow_cap_5, local wall 1.55 mm. Change: the boss is open on 71 % of its turn (the hole or its counterbore, 4.1 mm across, breaks into a pocket or the outside; 2.5 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 9.1 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 106 N of preload (from 300) in the torque spec.
- screw_elbow_cap_2 preload [primary]: SF 0.79, in-layer, 57 MPa at (173, 127, 2) at screw_elbow_cap_2, local wall 2.77 mm. Change: the boss is open on 71 % of its turn (the hole or its counterbore, 4.0 mm across, breaks into a pocket or the outside; 2.5 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 9.0 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 118 N of preload (from 300) in the torque spec.
- screw_elbow_cap_4 preload [primary]: SF 0.83, in-layer, 54 MPa at (128, 163, 2) at screw_elbow_cap_4, local wall 3.79 mm. Change: the boss is open on 71 % of its turn (the hole or its counterbore, 3.9 mm across, breaks into a pocket or the outside; 2.5 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 8.9 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 124 N of preload (from 300) in the torque spec.

### middle_proximal (PETG), min SF 0.38

- tendon fdp_middle 131 N (power_grasp) [primary]: SF 0.38, in-layer, 104 MPa at (125, 144, 11) at A2_out, local wall 7.72 mm. Change: wall 7.7 mm: a wall alone does not reach SF 2 here (it would take 18.0 mm) at the critical point, or a rib along the load; or a steel eyelet or sleeve at A2_out.
- tendon fdp_middle 131 N (home) [primary]: SF 0.43, in-layer, 104 MPa at (121, 112, 12) at A2_in, local wall 10.65 mm. Change: round the edge the cord turns on at A2_in to R 5.0 mm (now sharp: R 1.0, the cord radius); wall 10.6 mm: a wall alone does not reach SF 2 here (it would take 23.0 mm) under it; or a steel eyelet or sleeve at the site.
- ball 150 g 9 m/s [impact]: SF 0.52, in-layer, 59 MPa at (127, 159, 13), local wall 4.14 mm. Change: wall 4.1 mm: a wall alone does not reach SF 2 here (it would take 8.5 mm) at the critical point, or a rib along the load.
- tendon edc 35 N (power_grasp) [primary]: SF 1.48, in-layer, 30 MPa at (134, 110, 12) at ext_in, local wall 3.63 mm. Change: wall 3.6 to 4.5 mm at the critical point, or a rib along the load.

### thumb_proximal (PETG), min SF 0.38

- ball 150 g 9 m/s [impact]: SF 0.38, in-layer, 64 MPa at (129, 151, 9), local wall 4.64 mm. Change: wall 4.6 mm: a wall alone does not reach SF 2 here (it would take 11.0 mm) at the critical point, or a rib along the load.
- tendon epl 139 N (power_grasp) [primary]: SF 0.65, in-layer, 60 MPa at (134, 115, 10) at pp_in, local wall 5.47 mm. Change: round the edge the cord turns on at pp_in to R 3.5 mm (now sharp: R 1.0, the cord radius); wall 5.5 mm: a wall alone does not reach SF 2 here (it would take 10.0 mm) under it.
- tendon fpl 131 N (power_grasp) [primary]: SF 0.80, in-layer, 56 MPa at (124, 138, 10) at pp_out, local wall 4.45 mm. Change: wall 4.5 to 7.5 mm at the critical point, or a rib along the load.
- thumb_ip bearing across [bending]: SF 1.04, in-layer, 31 MPa at (123, 142, 10), local wall 7.59 mm. Change: wall round the bore 7.6 mm: a wall alone does not reach SF 2 here (it would take 15.0 mm); or a pressed bronze or steel bushing.
- tendon fpl 131 N (home) [primary]: SF 1.36, in-layer, 33 MPa at (121, 140, 12) at pp_out, local wall 1.65 mm. Change: wall 1.7 to 2.5 mm at the critical point, or a rib along the load.
- tendon epl 139 N (home): ILL POSED, not judged (a load has no place on the part (load 3 finds no surface of the part within reach of (134.6, 140.5, 10.4) mm)).

### index_proximal (PETG), min SF 0.39

- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.39, in-layer, 89 MPa at (125, 143, 11) at A2_out, local wall 10.52 mm. Change: wall 10.5 mm: a wall alone does not reach SF 2 here (it would take 24.0 mm) at the critical point, or a rib along the load; or a steel eyelet or sleeve at A2_out.
- tendon edc 35 N (power_grasp) [primary]: SF 0.43, in-layer, 106 MPa at (136, 107, 10) at ext_in, local wall 1.82 mm. Change: wall 1.8 to 4.0 mm at the critical point, or a rib along the load; or a steel eyelet or sleeve at ext_in.
- ball 150 g 9 m/s [impact]: SF 0.43, in-layer, 60 MPa at (127, 158, 13), local wall 3.95 mm. Change: wall 4.0 mm: a wall alone does not reach SF 2 here (it would take 8.5 mm) at the critical point, or a rib along the load.
- tendon fdp_index 131 N (home) [primary]: SF 0.51, in-layer, 89 MPa at (121, 114, 10) at A2_in, local wall 8.96 mm. Change: round the edge the cord turns on at A2_in to R 4.0 mm (now sharp: R 1.0, the cord radius); wall 9.0 mm: a wall alone does not reach SF 2 here (it would take 18.0 mm) under it.

### index_middle (PETG), min SF 0.40

- index_dip bearing across [bending]: SF 0.40, in-layer, 74 MPa at (128, 124, 15), local wall 0.01 mm. Change: a sliver 0.0 mm thick at the critical point: fill it, 1.5 mm at least; or a pressed bronze or steel bushing.
- tendon fdp_index 131 N (power_grasp) [primary]: SF 0.44, in-layer, 102 MPa at (121, 135, 12) at A4_out, local wall 2.36 mm. Change: round the edge the cord turns on at A4_out to R 5.0 mm (now sharp: R 1.0, the cord radius); wall 2.4 to 5.5 mm under it; or a steel eyelet or sleeve at the site.
- index_dip bearing along [primary]: SF 0.74, interlayer, 23 MPa at (128, 124, 7), local wall 3.25 mm. Change: wall round the bore 3.2 mm: a wall alone does not reach SF 2 here (it would take 9.0 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- ball tennis 58 g 9 m/s [impact]: SF 1.27, in-layer, 21 MPa at (128, 145, 18), local wall 5.25 mm. Change: wall 5.3 to 7.0 mm at the critical point, or a rib along the load.

### ring_middle (PETG), min SF 0.40

- tendon fdp_ring 131 N (power_grasp) [primary]: SF 0.40, in-layer, 112 MPa at (122, 137, 12) at A4_out, local wall 3.12 mm. Change: round the edge the cord turns on at A4_out to R 5.0 mm (now sharp: R 1.0, the cord radius); wall 3.1 to 7.0 mm under it; or a steel eyelet or sleeve at the site.
- ring_dip bearing along [primary]: SF 0.93, interlayer, 24 MPa at (128, 137, 14), local wall 4.42 mm. Change: wall round the bore 4.4 mm: a wall alone does not reach SF 2 here (it would take 10.0 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- ball tennis 58 g 9 m/s [impact]: SF 1.28, in-layer, 25 MPa at (128, 147, 4), local wall 5.03 mm. Change: wall 5.0 to 6.5 mm at the critical point, or a rib along the load.
- ring_dip bearing across: ILL POSED, not judged (rigid rotation).

### little_proximal (PETG), min SF 0.43

- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.43, in-layer, 64 MPa at (126, 137, 9) at A2_out, local wall 10.50 mm. Change: wall 10.5 mm: a wall alone does not reach SF 2 here (it would take 23.0 mm) at the critical point, or a rib along the load; or a steel eyelet or sleeve at A2_out.
- ball 150 g 9 m/s [impact]: SF 0.84, in-layer, 53 MPa at (128, 152, 6), local wall 3.65 mm. Change: wall 3.6 to 6.0 mm at the critical point, or a rib along the load.
- tendon edc 35 N (home) [primary]: SF 1.19, in-layer, 38 MPa at (133, 118, 8) at ext_in, local wall 3.32 mm. Change: round the edge the cord turns on at ext_in to R 2.0 mm (now sharp: R 1.0, the cord radius); wall 3.3 to 4.5 mm under it.
- tendon fdp_little 131 N (home) [primary]: SF 1.59, in-layer, 28 MPa at (121, 142, 8) at A2_out, local wall 4.42 mm. Change: round the edge the cord turns on at A2_out to R 1.5 mm (now sharp: R 1.0, the cord radius); wall 4.4 to 5.0 mm under it.

### little_middle (PETG), min SF 0.46

- tendon fdp_little 131 N (power_grasp) [primary]: SF 0.46, interlayer, 88 MPa at (121, 134, 8) at A4_out, local wall 1.58 mm. Change: round the edge the cord turns on at A4_out to R 4.5 mm (now sharp: R 1.0, the cord radius); wall 1.6 to 3.5 mm under it; or a steel eyelet or sleeve at the site; the load opens the layers: turn the part on the bed so it runs along them.
- little_dip bearing across [bending]: SF 0.55, in-layer, 81 MPa at (133, 126, 10), local wall 2.26 mm. Change: wall round the bore 2.3 mm: a wall alone does not reach SF 2 here (it would take 8.5 mm); or a pressed bronze or steel bushing.
- little_dip bearing along [primary]: SF 0.89, interlayer, 32 MPa at (128, 132, 13), local wall 4.76 mm. Change: wall round the bore 4.8 mm: a wall alone does not reach SF 2 here (it would take 11.0 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon edc 35 N (home) [primary]: SF 0.96, in-layer, 47 MPa at (132, 120, 8) at central_slip, local wall 1.62 mm. Change: face under the knot 1.6 to 2.5 mm; or a crimp seat with a washer.
- ball tennis 58 g 9 m/s [impact]: SF 1.09, in-layer, 26 MPa at (126, 142, 16), local wall 4.33 mm. Change: wall 4.3 to 6.0 mm at the critical point, or a rib along the load.
- tendon orl_little 69 N (power_grasp) [primary]: SF 1.81, in-layer, 25 MPa at (127, 128, 8) at cross, local wall 6.87 mm. Change: round the edge the cord turns on at cross to R 1.5 mm (now sharp: R 1.0, the cord radius); wall 6.9 to 7.5 mm under it.

### ring_proximal (PETG), min SF 0.53

- tendon fdp_ring 131 N (power_grasp) [primary]: SF 0.53, in-layer, 54 MPa at (125, 142, 10) at A2_out, local wall 9.23 mm. Change: wall 9.2 mm: a wall alone does not reach SF 2 here (it would take 18.0 mm) at the critical point, or a rib along the load.
- ball 150 g 9 m/s [impact]: SF 0.89, in-layer, 51 MPa at (128, 156, 7), local wall 3.77 mm. Change: wall 3.8 to 6.0 mm at the critical point, or a rib along the load.
- tendon edc 35 N (power_grasp) [primary]: SF 1.37, in-layer, 33 MPa at (133, 111, 11) at ext_in, local wall 3.44 mm. Change: wall 3.4 to 4.5 mm at the critical point, or a rib along the load.
- tendon fdp_ring 131 N (home) [primary]: SF 1.87, in-layer, 15 MPa at (122, 148, 10) at A2_out, local wall 3.95 mm. Change: round the edge the cord turns on at A2_out to R 1.5 mm (now sharp: R 1.0, the cord radius); wall 4.0 to 4.5 mm under it.

### forearm_sleeve_elbow (PETG), min SF 0.58

- screw_forearm_sleeve_elbow_2 preload [primary]: SF 0.58, in-layer, 76 MPa at (128, 90, 7) at screw_forearm_sleeve_elbow_2, local wall 3.36 mm. Change: the boss is open on 77 % of its turn (the hole or its counterbore, 5.4 mm across, breaks into a pocket or the outside; 8.0 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 10.4 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 87 N of preload (from 300) in the torque spec.
- screw_forearm_sleeve_elbow_1 preload [primary]: SF 0.65, in-layer, 60 MPa at (126, 168, 7) at screw_forearm_sleeve_elbow_1, local wall 3.56 mm. Change: the boss is open on 75 % of its turn (the hole or its counterbore, 3.6 mm across, breaks into a pocket or the outside; 2.9 mm of wall on the closed side): close it to a full ring of 2.5 mm wall (boss OD 8.6 mm) and rerun; or a brass heat-set insert M3 x 5.7 (boss OD 7.5 mm or more) with a washer under the head; or 97 N of preload (from 300) in the torque spec.
- press 20 N: ILL POSED, not judged (not solved: fixture "forearm_pro" lands on no surface of the part).

### thumb_trapezium (PETG), min SF 0.69

- thumb_cmc_flex bearing across [bending]: SF 0.69, interlayer, 59 MPa at (129, 131, 13), local wall 6.88 mm. Change: wall round the bore 6.9 mm: a wall alone does not reach SF 2 here (it would take 20.0 mm); or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- tendon tab_adductor 139 N (home) [primary]: SF 1.05, in-layer, 21 MPa at (133, 139, 12) at drum_anchor, local wall 9.85 mm. Change: face under the knot 9.8 mm: a wall alone does not reach SF 2 here (it would take 14.0 mm); or a crimp seat with a washer.
- tendon tab_abductor 139 N (power_grasp) [primary]: SF 1.19, in-layer, 22 MPa at (125, 131, 5) at drum_anchor, local wall 11.16 mm. Change: face under the knot 11.2 to 14.5 mm; or a crimp seat with a washer.

### carpus (PETG), min SF 0.86

- tendon wfx_extensor 129 N (home) [primary]: SF 0.86, interlayer, 21 MPa at (124, 143, 9) at dorsal_rod_anchor, local wall 9.92 mm. Change: face under the knot 9.9 mm: a wall alone does not reach SF 2 here (it would take 15.5 mm); or a crimp seat with a washer; the load opens the layers: turn the part on the bed so it runs along them.
- press 20 N [bending]: SF 1.02, interlayer, 31 MPa at (120, 144, 13), local wall 5.60 mm. Change: wall 5.6 to 8.0 mm at the critical point, or a rib along the load; the load opens the layers: turn the part on the bed so it runs along them.
- wrist_dev bearing along [primary]: SF 1.56, interlayer, 16 MPa at (124, 143, 8), local wall 9.52 mm. Change: wall round the bore 9.5 to 12.5 mm; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- wrist_dev bearing across [bending]: SF 1.97, interlayer, 17 MPa at (131, 142, 10), local wall 7.61 mm. Change: wall round the bore 7.6 to 8.0 mm; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.

### forearm_sleeve (PETG), min SF 1.07

- bore 5 bearing along [primary]: SF 1.07, interlayer, 40 MPa at (136, 169, 28), local wall 2.02 mm. Change: wall round the bore 2.0 to 4.0 mm; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.
- bore 4 bearing across [bending]: SF 1.11, in-layer, 40 MPa at (120, 169, 33), local wall 2.14 mm. Change: wall round the bore 2.1 to 4.0 mm; or a pressed bronze or steel bushing.
- bore 2 bearing along [primary]: SF 1.79, interlayer, 14 MPa at (132, 169, 26), local wall 1.88 mm. Change: wall round the bore 1.9 to 2.5 mm; or a pressed bronze or steel bushing; the load opens the layers: turn the part on the bed so it runs along them.

### spool_wrist (PETG), min SF 1.93

- tendon wfx_extensor 129 N (home) [primary]: SF 1.93, interlayer, 20 MPa at (127, 134, 1) at wfx_extensor_spool, local wall 1.11 mm. Change: face under the knot 1.1 to 1.5 mm; or a crimp seat with a washer; the load opens the layers: turn the part on the bed so it runs along them.

### palm_pad (TPU 95A), min SF 0.08, TPU: strain screen (see cad_requests.md)

- ball 150 g 9 m/s [impact]: SF 0.08, in-layer, 100 MPa at (167, 106, 15), local wall 4.08 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- press 20 N [bending]: SF 1.05, in-layer, 8 MPa at (169, 103, 13), local wall 2.14 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### ring_proximal_pad (TPU 95A), min SF 0.14, TPU: strain screen (see cad_requests.md)

- ball 150 g 9 m/s [impact]: SF 0.14, interlayer, 18 MPa at (134, 119, 1), local wall 3.45 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### thenar_pad (TPU 95A), min SF 0.22, TPU: strain screen (see cad_requests.md)

- ball 150 g 9 m/s [impact]: SF 0.22, in-layer, 25 MPa at (141, 116, 2), local wall 2.95 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- press 20 N [bending]: SF 1.85, in-layer, 4 MPa at (140, 114, 0), local wall 3.79 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### middle_proximal_pad (TPU 95A), min SF 0.29, TPU: strain screen (see cad_requests.md)

- ball 150 g 9 m/s [impact]: SF 0.29, in-layer, 18 MPa at (121, 118, 1), local wall 3.42 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### index_proximal_pad (TPU 95A), min SF 0.30, TPU: strain screen (see cad_requests.md)

- ball 150 g 9 m/s [impact]: SF 0.30, in-layer, 17 MPa at (121, 119, 1), local wall 2.57 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### thumb_proximal_pad (TPU 95A), min SF 0.30, TPU: strain screen (see cad_requests.md)

- ball 150 g 9 m/s [impact]: SF 0.30, in-layer, 16 MPa at (137, 122, 4), local wall 5.80 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### little_proximal_pad (TPU 95A), min SF 0.45, TPU: strain screen (see cad_requests.md)

- ball 150 g 9 m/s [impact]: SF 0.45, in-layer, 18 MPa at (121, 124, 1), local wall 1.51 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### ring_tip_pad (TPU 95A), min SF 0.57, TPU: strain screen (see cad_requests.md)

- fall 1 m on the fingertips [impact]: SF 0.57, in-layer, 12 MPa at (134, 124, 6), local wall 6.98 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- ball tennis 58 g 9 m/s [impact]: SF 0.99, in-layer, 7 MPa at (134, 124, 6), local wall 6.98 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- press 20 N [bending]: SF 1.77, in-layer, 3 MPa at (134, 124, 6), local wall 7.19 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### middle_tip_pad (TPU 95A), min SF 0.58, TPU: strain screen (see cad_requests.md)

- fall 1 m on the fingertips [impact]: SF 0.58, in-layer, 12 MPa at (123, 123, 5), local wall 6.82 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- ball tennis 58 g 9 m/s [impact]: SF 0.98, in-layer, 6 MPa at (122, 124, 6), local wall 7.11 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- press 20 N [bending]: SF 1.81, in-layer, 3 MPa at (122, 123, 5), local wall 6.75 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### wrist_skin (TPU 95A), min SF 0.59, TPU: strain screen (see cad_requests.md)

- wrist_flex bearing along [primary]: SF 0.59, interlayer, 10 MPa at (101, 128, 23), local wall 24.22 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### index_middle_pad (TPU 95A), min SF 0.75, TPU: strain screen (see cad_requests.md)

- ball tennis 58 g 9 m/s [impact]: SF 0.75, interlayer, 4 MPa at (136, 126, 3), local wall 5.49 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### middle_middle_pad (TPU 95A), min SF 0.94, TPU: strain screen (see cad_requests.md)

- ball tennis 58 g 9 m/s [impact]: SF 0.94, in-layer, 5 MPa at (136, 123, 4), local wall 7.37 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### little_tip_pad (TPU 95A), min SF 0.98, TPU: strain screen (see cad_requests.md)

- ball tennis 58 g 9 m/s [impact]: SF 0.98, in-layer, 5 MPa at (133, 129, 4), local wall 6.45 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- fall 1 m on the fingertips [impact]: SF 1.16, in-layer, 6 MPa at (133, 132, 2), local wall 4.35 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### ring_middle_pad (TPU 95A), min SF 1.00, TPU: strain screen (see cad_requests.md)

- ball tennis 58 g 9 m/s [impact]: SF 1.00, in-layer, 4 MPa at (135, 124, 4), local wall 6.28 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### index_tip_pad (TPU 95A), min SF 1.01, TPU: strain screen (see cad_requests.md)

- fall 1 m on the fingertips [impact]: SF 1.01, in-layer, 6 MPa at (134, 133, 3), local wall 4.25 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- ball tennis 58 g 9 m/s [impact]: SF 1.16, in-layer, 5 MPa at (134, 133, 3), local wall 4.25 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).

### thumb_tip_pad (TPU 95A), min SF 1.05, TPU: strain screen (see cad_requests.md)

- ball tennis 58 g 9 m/s [impact]: SF 1.05, in-layer, 4 MPa at (124, 121, 6), local wall 6.55 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
- fall 1 m on the fingertips [impact]: SF 1.05, in-layer, 4 MPa at (125, 120, 7), local wall 5.19 mm. Change: TPU: impact strain screen, not a stiff-part SF (see the pads line).
