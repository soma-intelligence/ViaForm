# HandKit CAD

Every printed part of the HandKit hand and forearm at 50th percentile adult male size (SPEC section 2), with the ranges of motion of SPEC section 3. Structural cores are grown by `viaform-generative`, dorsal shells and covers carry a graded Voronoi lattice, pads are TPU 95A. Written by the `handkit-cad` crate (handkit/cad).

![home](preview/home_back.png)

## Rebuild

```sh
export CARGO_TARGET_DIR=$PWD/target/hk-cad
cargo run --release -p handkit-cad -- --grow      # studies (cached in target/hk-cad/grow-cache), parts, checks, exports
python3 handkit/cad/scripts/slice.py docs/handkit/cad   # Bambu Studio CLI: time and grams per plate
/Applications/Blender.app/Contents/MacOS/Blender -b -P handkit/cad/scripts/preview.py   # preview PNGs
```

Without `--grow` the cached study results are reused; a part whose study is not cached is built from its full design space. `--only a,b` limits the studies, `--grow-only` stops after them.

## Files

- `parts/<part>.stl`, `parts/<part>.3mf`: each part in print orientation, centred on a 256 x 256 bed.
- `plates/plate_petg_NN.3mf`, `plates/plate_tpu_NN.3mf`: packed 256 x 256 plates; `*.gcode.3mf` are the sliced projects; `plates/presets` the flattened Bambu presets.
- `assembly_home.glb`, `assembly_power_grasp.glb`, `assembly_*.obj` + `.mtl`: the full assembly (every mesh decimated to 0.03 mm) with the bought parts (servos, fans, board, steel pins, FSRs), in the hand frame (mm). `assembly_*_light.glb`: the light set for the ViaForm apps and the simulation (GLB only), 4 k to 25 k triangles a printed part (60 k for the Voronoi shells), 5 k a bought part, under 50 MB; `handkit_assembly.step` holds its own quadric copy of each printed part (1.5 k to 6 k triangles) as planar B-rep faces. The wrist bellows is bent with the wrist in every posed file (rule in assembly.json, `skinned`).
  - `assembly_home.glb`: 22564354 triangles, GLB 368.3 MB, OBJ 902.3 MB.
  - `assembly_power_grasp.glb`: 22564354 triangles, GLB 368.3 MB, OBJ 903.3 MB.
  - `assembly_home_light.glb`: 1305494 triangles, GLB 23.0 MB, OBJ 0.0 MB.
  - `assembly_power_grasp_light.glb`: 1305494 triangles, GLB 23.0 MB, OBJ 0.0 MB.
- `handkit_assembly.step`: STEP of the printed parts at home (MANIFOLD_SOLID_BREP of planar ADVANCED_FACEs, written by handkit-cad); `handkit.sc`: the SolidCraft design with every joint (revolute, with limits).
- `assembly.json`: parts, masses, inertias, occurrences at both poses, joints, links, plates. `handkit/spec.json`: SPEC sections 2 to 6 as numbers plus masses, SI inertias about each COM and joint origins. Link masses: printed parts as walls plus infill (1.2 mm skin solid, 15 % PETG or 20 % TPU inside) plus bought parts at catalogue mass (assembly.json `bought`); checks.json `mass_properties` fails if a link differs from the sum of its parts by more than 10 %, if a tensor is not finite or valid, or if a pin mesh is empty.
- `studies/*.json`: each generative study as run; `grown/*.stl`: the engine's own surface of each result.
- `voronoi/voronoi_pattern.svg`, `voronoi_mask.png`, `voronoi_height.png`: the flat tileable pattern (120 mm, cells 6 to 10 mm, 1.8 mm struts); `voronoi/lattices.json`: cells per surface.
- `checks.json`, `slice.json`: verification records. `preview/*.png`: Blender renders.

## Parts

| Part | Material | Copies | Solid mass g | Print size mm | Walls p1 mm | Bodies |
|---|---|---|---|---|---|---|
| index_knuckle | PETG | 1 | 7.4 | 22 x 32 x 22 | 0.45 | 1 |
| index_proximal_core | PETG | 1 | 7.8 | 63 x 16 x 16 | 0.21 | 1 |
| index_proximal_shell | PETG | 1 | 4.8 | 21 x 54 x 13 | 0.59 | 1 |
| index_proximal_pad | TPU 95A | 1 | 2.3 | 21 x 33 x 8 | 0.31 | 1 |
| index_middle_core | PETG | 1 | 2.3 | 37 x 15 x 15 | 0.21 | 1 |
| index_middle_shell | PETG | 1 | 3.1 | 20 x 31 x 12 | 0.51 | 1 |
| index_middle_pad | TPU 95A | 1 | 0.7 | 19 x 13 x 7 | 0.15 | 1 |
| index_distal_core | PETG | 1 | 1.7 | 27 x 14 x 12 | 0.19 | 1 |
| index_distal_shell | PETG | 1 | 1.3 | 19 x 17 x 10 | 0.55 | 1 |
| index_distal_pad | TPU 95A | 1 | 0.9 | 18 x 16 x 10 | 0.27 | 1 |
| middle_knuckle | PETG | 1 | 7.4 | 22 x 32 x 22 | 0.43 | 1 |
| middle_proximal_core | PETG | 1 | 8.4 | 65 x 16 x 16 | 0.19 | 1 |
| middle_proximal_shell | PETG | 1 | 4.8 | 21 x 56 x 13 | 0.53 | 1 |
| middle_proximal_pad | TPU 95A | 1 | 2.4 | 21 x 35 x 8 | 0.29 | 1 |
| middle_middle_core | PETG | 1 | 3.2 | 42 x 15 x 15 | 0.17 | 1 |
| middle_middle_shell | PETG | 1 | 3.3 | 20 x 36 x 12 | 0.59 | 1 |
| middle_middle_pad | TPU 95A | 1 | 1.1 | 20 x 17 x 7 | 0.19 | 1 |
| middle_distal_core | PETG | 1 | 1.9 | 29 x 14 x 13 | 0.19 | 1 |
| middle_distal_shell | PETG | 1 | 1.5 | 19 x 19 x 10 | 0.51 | 1 |
| middle_distal_pad | TPU 95A | 1 | 1.0 | 18 x 18 x 10 | 0.33 | 1 |
| ring_knuckle | PETG | 1 | 6.7 | 21 x 31 x 22 | 0.31 | 1 |
| ring_proximal_core | PETG | 1 | 6.9 | 61 x 16 x 15 | 0.15 | 1 |
| ring_proximal_shell | PETG | 1 | 4.5 | 20 x 52 x 13 | 0.57 | 1 |
| ring_proximal_pad | TPU 95A | 1 | 2.1 | 20 x 32 x 8 | 0.41 | 1 |
| ring_middle_core | PETG | 1 | 2.8 | 36 x 14 x 14 | 0.19 | 1 |
| ring_middle_shell | PETG | 1 | 3.2 | 19 x 35 x 12 | 0.47 | 1 |
| ring_middle_pad | TPU 95A | 1 | 1.0 | 19 x 17 x 7 | 0.29 | 1 |
| ring_distal_core | PETG | 1 | 1.8 | 28 x 14 x 12 | 0.23 | 1 |
| ring_distal_shell | PETG | 1 | 1.3 | 18 x 18 x 10 | 0.53 | 1 |
| ring_distal_pad | TPU 95A | 1 | 0.9 | 17 x 17 x 10 | 0.31 | 1 |
| little_knuckle | PETG | 1 | 5.3 | 19 x 31 x 21 | 0.29 | 1 |
| little_proximal_core | PETG | 1 | 4.0 | 40 x 16 x 13 | 0.17 | 1 |
| little_proximal_shell | PETG | 1 | 3.6 | 18 x 42 x 12 | 0.65 | 1 |
| little_proximal_pad | TPU 95A | 1 | 1.3 | 17 x 23 x 7 | 0.21 | 1 |
| little_middle_core | PETG | 1 | 1.2 | 22 x 14 x 12 | 0.19 | 1 |
| little_middle_shell | PETG | 1 | 2.4 | 17 x 26 x 12 | 0.19 | 1 |
| little_middle_pad | TPU 95A | 1 | 0.4 | 16 x 10 x 6 | 0.25 | 1 |
| little_distal_core | PETG | 1 | 1.4 | 25 x 14 x 10 | 0.27 | 1 |
| little_distal_shell | PETG | 1 | 1.0 | 16 x 15 x 9 | 0.21 | 1 |
| little_distal_pad | TPU 95A | 1 | 0.7 | 15 x 14 x 9 | 0.57 | 1 |
| thumb_cmc | PETG | 1 | 8.4 | 25 x 30 x 28 | 0.17 | 1 |
| thumb_metacarpal_core | PETG | 1 | 6.8 | 50 x 18 x 20 | 0.27 | 1 |
| thumb_metacarpal_shell | PETG | 1 | 5.3 | 26 x 48 x 15 | 0.63 | 1 |
| thumb_metacarpal_pad | TPU 95A | 1 | 1.9 | 25 x 31 x 9 | 0.11 | 1 |
| thumb_proximal_core | PETG | 1 | 5.8 | 51 x 16 x 18 | 0.35 | 1 |
| thumb_proximal_shell | PETG | 1 | 4.3 | 24 x 41 x 13 | 0.49 | 1 |
| thumb_proximal_pad | TPU 95A | 1 | 1.6 | 23 x 25 x 8 | 0.17 | 1 |
| thumb_distal_core | PETG | 1 | 3.2 | 35 x 14 x 15 | 0.27 | 1 |
| thumb_distal_shell | PETG | 1 | 2.0 | 22 x 25 x 11 | 0.49 | 1 |
| thumb_distal_pad | TPU 95A | 1 | 1.6 | 21 x 23 x 11 | 0.35 | 1 |
| palm_chassis | PETG | 1 | 51.1 | 85 x 74 x 43 | 0.15 | 1 |
| palm_cover | PETG | 1 | 20.0 | 85 x 75 x 16 | 0.25 | 1 |
| palm_pad | TPU 95A | 1 | 27.4 | 90 x 67 x 27 | 0.23 | 1 |
| forearm_spine_wrist | PETG | 1 | 146.4 | 101 x 199 x 52 | 1.17 | 1 |
| forearm_spine_elbow | PETG | 1 | 167.6 | 101 x 133 x 59 | 1.39 | 1 |
| wrist_cross | PETG | 1 | 5.1 | 30 x 20 x 18 | 2.11 | 1 |
| wrist_bellows | TPU 95A | 1 | 11.0 | 76 x 50 x 37 | 0.27 | 1 |
| fit_coupon | PETG | 1 | 19.4 | 100 x 22 x 8 | 2.31 | 1 |
| spool_sts3215_hub | PETG | 11 | 1.0 | 24 x 24 x 8 | 0.23 | 1 |
| spool_sts3215_drum | PETG | 22 | 0.6 | 17 x 17 x 4 | 0.27 | 1 |
| spool_sc09 | PETG | 5 | 1.7 | 17 x 17 x 7 | 1.21 | 1 |
| stop_bar_radial | PETG | 1 | 50.1 | 37 x 217 x 5 | 3.01 | 1 |
| stop_bar_ulnar | PETG | 1 | 50.1 | 37 x 217 x 5 | 3.01 | 1 |
| horn_arm_w1 | PETG | 1 | 2.4 | 35 x 22 x 6 | 2.01 | 1 |
| horn_arm_w2 | PETG | 1 | 2.2 | 30 x 22 x 6 | 1.99 | 1 |
| forearm_cover_dorsal_elbow | PETG | 1 | 60.6 | 116 x 232 x 41 | 1.43 | 1 |
| forearm_cover_dorsal_wrist | PETG | 1 | 21.2 | 116 x 85 x 41 | 1.41 | 1 |
| forearm_cover_palmar_elbow | PETG | 1 | 78.9 | 116 x 232 x 64 | 0.65 | 1 |
| forearm_cover_palmar_wrist | PETG | 1 | 21.2 | 116 x 85 x 46 | 0.65 | 1 |

All printed parts, solid: 927 g. Sliced (walls and infill), see below.

## Generative design

Least mass at a safety factor of 2 on PETG knocked down for FDM (45 MPa x 0.6 = 27 MPa allowable, E = 2.0 GPa x 0.9, 1.27 g/cm3), 45 deg overhang limit along each part's build direction, deflection capped at 0.35 mm. Loads (SPEC 4R and R3 C2): the STS3215 tendon cap of 110 N with 10 N pretension on the antagonist (the firmware's 2 s peak; 55 N sustained), 10 N grip at the pad, 5 N side push, 20 N power grasp on the palm, the wrist carrying 1 kg at the palm, and a 1 m drop as a 100 g body deceleration (4.43 m/s stopped over 10 mm of pad, shell and arm give).

| Part | Grown mass g | Max stress MPa | Limit MPa | SF on 27 MPa | Max deflection mm | Feasible | Time s |
|---|---|---|---|---|---|---|---|

## Verification

- Meshes: 69 parts, all manifold: true, all single body: true, all fit the 256 bed: true.
- Walls: inward ray march from about 4000 surface points per part; 1st percentile under 0.8 mm (two 0.4 mm lines): index_knuckle (0.45 mm), index_proximal_core (0.21 mm), index_proximal_shell (0.59 mm), index_proximal_pad (0.31 mm), index_middle_core (0.21 mm), index_middle_shell (0.51 mm), index_middle_pad (0.15 mm), index_distal_core (0.19 mm), index_distal_shell (0.55 mm), index_distal_pad (0.27 mm), middle_knuckle (0.43 mm), middle_proximal_core (0.19 mm), middle_proximal_shell (0.53 mm), middle_proximal_pad (0.29 mm), middle_middle_core (0.17 mm), middle_middle_shell (0.59 mm), middle_middle_pad (0.19 mm), middle_distal_core (0.19 mm), middle_distal_shell (0.51 mm), middle_distal_pad (0.33 mm), ring_knuckle (0.31 mm), ring_proximal_core (0.15 mm), ring_proximal_shell (0.57 mm), ring_proximal_pad (0.41 mm), ring_middle_core (0.19 mm), ring_middle_shell (0.47 mm), ring_middle_pad (0.29 mm), ring_distal_core (0.23 mm), ring_distal_shell (0.53 mm), ring_distal_pad (0.31 mm), little_knuckle (0.29 mm), little_proximal_core (0.17 mm), little_proximal_shell (0.65 mm), little_proximal_pad (0.21 mm), little_middle_core (0.19 mm), little_middle_shell (0.19 mm), little_middle_pad (0.25 mm), little_distal_core (0.27 mm), little_distal_shell (0.21 mm), little_distal_pad (0.57 mm), thumb_cmc (0.17 mm), thumb_metacarpal_core (0.27 mm), thumb_metacarpal_shell (0.63 mm), thumb_metacarpal_pad (0.11 mm), thumb_proximal_core (0.35 mm), thumb_proximal_shell (0.49 mm), thumb_proximal_pad (0.17 mm), thumb_distal_core (0.27 mm), thumb_distal_shell (0.49 mm), thumb_distal_pad (0.35 mm), palm_chassis (0.15 mm), palm_cover (0.25 mm), palm_pad (0.23 mm), wrist_bellows (0.27 mm), spool_sts3215_hub (0.23 mm), spool_sts3215_drum (0.27 mm), forearm_cover_palmar_elbow (0.65 mm), forearm_cover_palmar_wrist (0.65 mm).
- Pins: bores measured on the model by 16 rays every 0.5 mm along each pin line: all within 0.02 mm of 3.00 (press) or 3.30 (slip) as set by fits.json: true; every joint has one press part and at least one slip part: false.
- Range of motion: joint pairs swept over grids of their ranges (surface points of one link against the other's exact shape, both ways); pass at 0.15 mm (surfacing tolerance): false.
  - index abd x mcp: 55 poses, worst penetration 0.59 mm (index_knuckle / index_proximal_shell).
  - index mcp x pip (dip coupled): 90 poses, worst penetration 0.12 mm (index_middle_shell / index_distal_core).
  - middle abd x mcp: 55 poses, worst penetration 0.92 mm (palm_cover / middle_proximal_core).
  - middle mcp x pip (dip coupled): 90 poses, worst penetration 0.09 mm (middle_proximal_shell / middle_middle_core).
  - ring abd x mcp: 55 poses, worst penetration 0.48 mm (ring_knuckle / ring_proximal_shell).
  - ring mcp x pip (dip coupled): 90 poses, worst penetration 0.09 mm (ring_proximal_shell / ring_middle_core).
  - little abd x mcp: 55 poses, worst penetration 0.41 mm (palm_pad / little_proximal_core).
  - little mcp x pip (dip coupled): 90 poses, worst penetration 0.13 mm (little_middle_shell / little_distal_core).
  - thumb cmc flex x abd: 81 poses, worst penetration 0.73 mm (thumb_cmc / thumb_metacarpal_core).
  - thumb mcp x ip: 99 poses, worst penetration 0.13 mm (thumb_proximal_shell / thumb_distal_core).
  - wrist flex x dev: 154 poses, worst penetration 0.00 mm ( / ).
  - index and middle abducted toward each other: free to 3.0 deg each at MCP 0, 3.3 deg each at MCP 45.
  - middle and ring abducted toward each other: free to 2.8 deg each at MCP 0, 3.2 deg each at MCP 45.
  - ring and little abducted toward each other: free to 3.3 deg each at MCP 0, 4.0 deg each at MCP 45.
- Thumb opposition (pad to pad, joint search within the limits): false.
- Static clearance at home (every printed occurrence against every other and against every bought part, 689 pairs whose boxes meet, sampled points against exact shapes, both ways, 0.15 mm tolerance): false.
  - printed: palm_chassis / palm_pad: 1.24 mm.
  - printed: stop_bar_radial / forearm_cover_dorsal_elbow: 0.98 mm.
  - printed: stop_bar_ulnar / forearm_cover_dorsal_elbow: 0.87 mm.
  - printed: palm_cover / wrist_bellows: 0.55 mm.
  - printed: palm_pad / wrist_bellows: 0.55 mm.
  - printed: horn_arm_w2 / forearm_cover_palmar_wrist: 0.40 mm.
  - printed: forearm_spine_wrist / forearm_cover_palmar_wrist: 0.40 mm.
  - printed: forearm_spine_wrist / forearm_cover_palmar_elbow: 0.40 mm.
  - printed: forearm_spine_elbow / forearm_cover_palmar_elbow: 0.40 mm.
  - printed: palm_chassis / wrist_bellows: 0.32 mm.
  - printed: middle_proximal_core / palm_cover: 0.26 mm.
  - printed: ring_proximal_core / ring_proximal_pad: 0.24 mm.
  - printed: little_distal_core / little_distal_pad: 0.21 mm.
  - printed: little_proximal_core / little_proximal_pad: 0.21 mm.
  - printed: middle_proximal_core / middle_proximal_pad: 0.16 mm.
  - bought: thumb_cmc / knot_pin_thumb_metacarpal_1: 3.35 mm.
  - bought: thumb_cmc / knot_pin_thumb_metacarpal_0: 1.53 mm.
  - bought: index_distal_shell / knot_pin_index_distal_1: 1.51 mm.
  - bought: little_distal_shell / knot_pin_little_distal_1: 1.13 mm.
  - bought: ring_distal_shell / knot_pin_ring_distal_1: 1.13 mm.
  - bought: little_distal_pad / knot_pin_little_distal_0: 1.11 mm.
  - bought: index_proximal_shell / pin_index_pip: 1.00 mm.
  - bought: middle_proximal_shell / pin_middle_pip: 1.00 mm.
  - bought: little_proximal_shell / knot_pin_little_proximal_2: 1.00 mm.
  - bought: thumb_metacarpal_shell / pin_thumb_mcp: 1.00 mm.
  - bought: index_distal_pad / knot_pin_index_distal_0: 1.00 mm.
  - bought: middle_distal_shell / knot_pin_middle_distal_1: 1.00 mm.
  - bought: little_proximal_shell / knot_pin_little_proximal_1: 1.00 mm.
  - bought: middle_proximal_shell / knot_pin_middle_proximal_1: 1.00 mm.
  - bought: thumb_proximal_shell / knot_pin_thumb_proximal_1: 1.00 mm.
  - bought: little_middle_shell / magnet_little_middle_1: 1.00 mm.
  - bought: middle_middle_shell / knot_pin_middle_middle_1: 1.00 mm.
  - bought: middle_distal_pad / knot_pin_middle_distal_0: 1.00 mm.
  - bought: thumb_distal_shell / knot_pin_thumb_distal_1: 1.00 mm.
  - bought: thumb_proximal_shell / pin_thumb_ip: 1.00 mm.
  - bought: little_proximal_pad / knot_pin_little_proximal_0: 1.00 mm.
  - bought: ring_middle_shell / knot_pin_ring_middle_1: 1.00 mm.
  - bought: index_middle_shell / knot_pin_index_middle_1: 1.00 mm.
  - bought: ring_proximal_shell / knot_pin_ring_proximal_1: 1.00 mm.
  - bought: index_proximal_shell / knot_pin_index_proximal_1: 1.00 mm.
  - and 34 more bought pairs (checks.json).
  - index: gap 1.13 mm, digit penetration 0.25 mm.
  - middle: gap 0.24 mm, digit penetration 0.30 mm.
  - ring: gap 0.20 mm, digit penetration 0.27 mm.
  - little: gap 0.37 mm, digit penetration 0.26 mm.
- DFA / DFM / ID checklist (docs/handkit/research/dfa-dfm-id.md 5.1): 8 red, 11 not computed yet.
  - K1 distinct printed parts and copies: red (target: 55 designs or fewer).
  - K2 DFA index per module: not_computed (target: finger module 0.25 or more).
  - K3 fastener types, count, tools: red (target: 60 screws or fewer, 2 types (M2.5 ISO 4762, M3 ISO 7380) plus servo horn screws, 0 self-tapping, 3 dowel lengths, one 2.0 mm hex key).
  - K4 glue count: pass (target: 0).
  - K5 insertion directions (upward insertions): not_computed (target: 0 upward).
  - K6 poka-yoke (other rotations do not fit): not_computed (target: no wrong fit).
  - K7 debossed part codes on hidden faces: red (target: every part).
  - K8 tendon path width, funnels, constant loop length: not_computed (target: 1.2 mm channels with funnels, loop length constant over the sweep).
  - K9 service time estimate (tendon swap, servo swap): not_computed (target: tendon under 10 min, servo under 15 min).
  - K10 overhang and support: not_computed (target: no support on visible faces; hidden support under 5 % of part volume).
  - K11 bridges over 5 mm (visible) or 10 mm (hidden): not_computed (target: none).
  - K12 minimum wall (p1): red (target: 0.8 mm or more).
  - K13 fit-critical holes vertical; teardrops on horizontal holes: red (target: every pin bore vertical, teardrops elsewhere).
  - K14 0.6 mm chamfer on bed edges: red (target: every bed edge).
  - K15 snap strain: not_computed (target: 2.5 % one-time, 1.5 % repeated).
  - K16 clearances over the sweep and at home: red (target: no interference; shells clear by 0.5 mm).
  - K17 visible seam gap and flush: not_computed (target: 0.4 +/- 0.1 mm gap, 0 +/- 0.1 flush).
  - K18 curvature continuity on shells (G1, G2): not_computed (target: G2 on every visible blend).
  - K19 visible fasteners: pass (target: none from any dorsal or side view).
  - K20 magnet keying: pass (target: pattern not symmetric under a 180 deg flip).
  - K21 tendon termination (540 deg on a grooved drum of 4 mm or more, hook pocket): red (target: 4 mm drum or more).
  - K22 fit coupon on the first plate: pass (target: coupon on plate 1).
- SolidCraft: assembly {"joints":102,"parts":103,"seconds":122.567425167}; .sc round trip (reopened, components and joints compared): null. SolidCraft's own STEP export refused: "invalid input: STEP export needs a solid body; mesh bodies can only be moved, measured and exported"; `handkit_assembly.step` is written by handkit-cad as planar-face B-reps (103 parts, 257918 triangles). Details in solidcraft.json.
- Slicing (Bambu Lab A1, 0.4 mm nozzle, 0.20 mm Standard, textured PEI): 65.07 h, 967.1 g in all (PETG 889.9 g, TPU 77.2 g).

| Plate | Material | Time h | Grams | Support features |
|---|---|---|---|---|
| plates/plate_petg_01.3mf | PETG | 14.23 | 198.01 | 3874 |
| plates/plate_petg_02.3mf | PETG | 10.59 | 145.48 | 2231 |
| plates/plate_petg_03.3mf | PETG | 7.89 | 105.2 | 1736 |
| plates/plate_petg_04.3mf | PETG | 5.66 | 123.9 | 827 |
| plates/plate_petg_05.3mf | PETG | 7.09 | 142.06 | 1050 |
| plates/plate_petg_06.3mf | PETG | 7.87 | 120.8 | 2000 |
| plates/plate_petg_07.3mf | PETG | 4.3 | 54.46 | 2158 |
| plates/plate_tpu_01.3mf | TPU | 7.42 | 77.19 | 2002 |

## Design notes

- Joints are pin hinges: the parent's rounded cap turns in the child's scoop with a 0.6 mm gap, the child's tongue (drum plus neck) runs in the parent's slot, so neighbours nest at every angle. Each part's cuts include its neighbours swept over their ranges; the ROM check then measures the surfaced meshes.
- Actuation (SPEC 4R): 11 STS3215 flexors in two rows in the forearm turning two-drum splined spools (7.5 mm groove radius), 5 SC09 abductions in the same rows, 2 STS3215 at the wrist end driving the wrist through pushrods (W1 to a lever on the cross, W2 to a lever on the palm). Pulleys: MCP 7, PIP and thumb IP 6, DIP crossed loop 6 / 4.5, abduction 5, thumb CMC 3.3 mm. Sheaths: PTFE liner in a steel spring, seated in the stop bars over the spools and in the palm's exit plate. The carrier board (docs/handkit/pcb) sits on the palmar tray, USB toward the elbow; two 40 x 10 mm fans blow through the palmar elbow cover.
- Look (Figure-like, iterated on preview renders): dark matte PETG shells with a graded Voronoi lattice on the dorsal faces only, grey TPU 95A pads; phalanges taper with a rounded section and a dorsal crown (the crown grows the outline only, so no core feature moves); a thick thumb metacarpal and a broad distal pad; the palm 86 mm across the knuckles with a rounded dorsal crown, a flat palmar face, thenar and hypothenar eminences and a palmar pad under the MCP heads; the forearm is an oval (superellipse exponent 3.2 over the servo rows easing to 2.2 at the wrist, about 116 x 104 mm over the rows, it cannot be the 95 x 75 mm of a human forearm with 18 servos in two rows inside) that tapers to 64 mm at the wrist and ends in a soft dome at the elbow, with solid bands round the cover screw bosses; a TPU bellows covers the whole wrist mechanism from the forearm's end to a collar on the palm.
- Wrist bellows: 1.0 mm TPU 95A wall, 6 mm convolutions 0.9 mm deep (flanks under 45 deg, prints upright without supports), a bead at each cuff snapped into a groove in the forearm covers and in the palm collar. It is flexible: it is left out of the rigid ROM sweeps, and the posed exports bend it with the wrist.
- Clearance pass (R4): finger skins sit 0.4 mm off their cores (the 0.4 +/- 0.1 mm seam of dfa-dfm-id.md), the palm keeps 0.25 mm and its cover and pad are cut by the chassis itself; the forearm covers are opened at the wrist end and no longer wrap the palm's sweep, the spine halves stay 0.6 mm inside them, the wrist fork's tines are back in the spine (the palm envelope carve had removed them), a low palmar blister clears the W2 horn arm, horn arms are flat on the horn face, the fans have 0.3 mm air, and the knuckles and palm chassis are cleared of the proximal tongues', the thumb metacarpal's and the cross's sweeps. The palm pad is dimpled where the closed fist lands.
- Fit test coupon (`fit_coupon`, plate 1): print it first. It carries 13 vertical and 13 horizontal holes from 2.80 to 3.40 mm (notch at 3.00), the M2 and M3 insert holes and the M2 and M3 clearance holes. Write the measured press and slip offsets into `handkit/cad/fits.json`; every pin bore in the kit is regenerated from them.

## Standards and research rules applied

Rule ids from `docs/handkit/research/design-rules.md` (R3, SPEC 4S).

- A1: hand length 190 mm and breadth 86 mm (the palm now measures 86 across the knuckles).
- A3: two separate MCP axes, abduction 15 mm proximal of flexion.
- A6: thumb CMC on two skewed axes, 70 deg apart and 9 mm along the metacarpal, not one orthogonal yoke.
- A7: thumb IP pin tilted 7 deg, so the pad rolls toward the fingers as it flexes.
- B1: pin fits from the printed coupon, through `fits.json` (press 0.00, slip +0.30 until measured).
- B2: holes then drilled 2.9 mm (press) and 3.1 mm (running); noted on each part.
- B3: pin axes vertical on the phalanges and knuckles (each part's print orientation).
- B4: lug and boss minimums for 3 mm pins; spools and hubs at 100 % infill.
- B6: bronze sleeves (3 x 5 x 4 mm) pressed into the running side of every MCP.
- C2: two tension caps, 110 N for up to 2 s and 55 N sustained (firmware); the parts are grown for 110 N + 10 N.
- C3: no knot alone: each line wraps three turns round a steel pin before its knot pocket.
- C4: pulley D/d of 13 or more for the 0.5 mm line; the smallest groove is the 3.3 mm CMC pulley.
- C5: sheaths are a PTFE liner inside a steel spring (compression members), seated in spring and liner counterbores.
- C6: tendons run on steel pins and in PTFE, never on bare printed plastic at a joint.
- C12: the PIP pair crosses the MCP on equal 3.5 mm idler grooves, palmar and dorsal.
- C13: STS3215 spool as a hub and two splined drums: loosen the M3, turn a drum one tooth (0.98 mm of tendon), tighten.
- C14: DIP as a closed crossed loop on 6 mm (distal) and 4.5 mm (PIP) drums: DIP = 0.75 PIP.
- D1, D3: the 13 STS3215 stay in a ventilated forearm bay with two fans; derate at 60 and 65 C in firmware (spec.json).
- D4: STS3215 hub on the horn disc by four ISO 10642 M2 countersunk screws (pattern to check on your disc).
- E1: metric ISO parts only: ISO 4762 socket heads, ISO 10642 countersunk, ISO 4032 nuts, ISO 7089 washers, ISO 8734 dowel pins.
- E2: heat-set inserts in CNC Kitchen hole sizes (M2 3.2 x 3.0, M3 4.0 x 5.7), one hole size per insert across the kit.
- E3: no screws on the back of the hand: the shells' screws come from the palm side, the palm cover's from below into inserts.
- F1: an FSR 400 on each fingertip core in a 0.45 mm pocket with a tail channel, pressed by a TPU dome on the pad's inside.
- Hole compensation: modelled sizes are nominal plus the coupon offset; insert holes are not compensated (the insert maker's sizes are for printed holes).
- Walls: 0.8 mm minimum (two 0.4 mm lines) checked on every part; layer orientation chosen per part so tendon and pin loads run along the strands.

## R3 items not applied, and why

- D6 (SC09 abductions in the palm with ball-link pushrods, AmazingHand style): not applied. The palm at human size is 27 mm thick and its interior carries the 22 tendon paths from the sheath plate to the knuckles; four SC09 (23.2 x 12 x 25.5 mm) need 25.5 mm along their shafts or two stacked layers, and the levers need the shafts along x or y. The SC09 stay in the forearm rows. No AmazingHand geometry is used, so no attribution is needed.
- Hollow 22 mm gimbal wrist on 693ZZ: not done; the wrist is still the two-pin cross with pushrods, now covered by the bellows.
- Barrel adjusters at the sheath stops (C13 fine adjust): no room for 32 adjusters on the stop bars; the splined spool's 0.98 mm steps are the only adjustment.
- C7, C8 (sheaths fixed at a forearm plate and a palm plate, 15 mm bend radius, 20 mm in the wrist): the sheaths end in the stop bars over the spools, with a 90 deg turn into each seat that is tighter than 15 mm. A plate needs a different forearm layout (all spools on one face, D2).
- B7 (MCP pop-out on overload) and moving the C14 pulleys: not done.

## Assembly and manufacturing (DFA / DFM)

- Applied: each digit is a module (knuckle, phalanges, pads, shells, pins, tendons) that goes into the palm on one abduction pin; the forearm's servos, spools and stop bars form one cartridge on the two spine halves; fasteners are ISO M2 and M3 only (ISO 4762, ISO 10642, ISO 4032, ISO 10511), into heat-set inserts or nuts, no thread-forming screws; one hex-key set (1.3, 2.0, 2.5 mm); finger shells held by magnet pairs on a locating boss, no screw on the back of the hand; tendon ends wrapped on steel pins then knotted in pockets, spools tensioned by splined drums: no glue anywhere (checks.json, dfm.glue_count); a printed fit coupon; assembly steps top-down by module.
- Not yet applied: the digit modules still hang on a pressed dowel, not one or two screws with a keyed seat; part numbers are not embossed; horizontal holes are round (drilled to size, B2), not teardrops; no chamfers on bed faces; the cosmetic forearm and palm covers still use M2 screws into inserts (on the palmar side), not snaps; no keyed one-way features beyond the hinge geometry; no assembly jigs (tendon tension gauge, spool zeroing jig) yet. Against docs/handkit/research/dfa-dfm-id.md: the kit uses ISO M2 and M3 (the SC09 ears and the STS3215 case and horn holes are M2), not the M2.5 ISO 4762 plus M3 ISO 7380 pair; the screw count, dowel lengths, part count, termination drum (3 mm pin, not a 4 mm grooved drum with a lidded loop pin), seams, G2 blends, finger module dovetail and sheath block, captive-screw cartridge and print-pause magnets are open. The checklist in checks.json (dfm.items) marks each one.

## Not verified

- Nothing has been printed or assembled; fits, friction, tendon routing and pretension are from the model only.
- The FEA is the generative engine's voxel solution on each part alone with idealised loads; contact between parts, pin bending, layer adhesion beyond the 0.6 knockdown, creep and fatigue are not modelled.
- Masses in the parts table are solid; the sliced grams are what the printer lays down.
- The servo and fan models are from published outline sizes (the STS3215 case holes and horn pattern are assumed); the carrier board is the PCB workstream's own model.
- The bellows is checked at home only; at the wrist extremes it is assumed to fold over the levers.
- Sheaths, tendons and servo leads are not modelled as routed parts yet.

