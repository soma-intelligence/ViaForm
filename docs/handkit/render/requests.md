# Render workstream: requests to the other workstreams (R5)

Written 2026-11-27 by the render workstream. Each item says what the R5 technical dossier and
the catch film read, and what they do when it is missing. Nothing here blocks your work; the
render pipeline reads whatever exists when `docs/handkit/cad/FROZEN` appears.

## CAD (docs/handkit/cad)

1. `assembly.json`, keep the pass 14 keys (joints, links, occurrences, parts, bought,
   bought_in_previews, poses_deg). The render poses every part through `joints` and
   `occurrences`, so a new joint (pronation) only needs to be a joint there, with its child link
   (for example `radius` or `wrist_base`) and its limits.
2. Muscle units: please add a list `muscle_units`, one row per unit:
   `{"name": "FDP2", "human": "flexor digitorum profundus (index)", "objects": ["<GLB object names of the motor, stage, spool>"], "joints": ["index_mcp", "index_pip"], "centre_hand_mm": [x, y, z]}`.
   Missing: the render finds units by GLB object name (anything named `mu_<unit>_*`,
   `unit_<unit>_*` or containing the unit name) and, failing that, labels the motors by order.
3. Tendons: please add `tendons`, one row per tendon, each a polyline of points fixed to links:
   `{"name": "FDP2", "unit": "FDP2", "points": [{"link": "forearm", "p_mm": [x, y, z]}, {"link": "index_proximal", "p_mm": [...]}, ...], "pulleys": ["A1", "A2", "A3", "A4"]}`
   with points in the link frame at home, so the render poses them with the hand. Name the
   pulley and retinaculum objects in the GLB (`pulley_A1_index`, `carpal_tunnel`,
   `extensor_retinaculum`, `orl_index`). Missing: the dossier draws a schematic route through
   the joint frames, clearly marked as schematic.
4. Part numbers: a `part_no` per part and per bought item (for example `HK-R5-101`), and a
   `screws` list (`{"name": "M3x8 ISO 4762", "qty": n, "where": "..."}`). Missing: the render
   numbers parts in assembly order and prints "HK-R5-" plus that number.
5. Elbow cap: a part named `elbow_cap` (holding the cable gland and the 1/4-20 insert). The
   photoreal shots frame the forearm to it; the check fails if any object reaches past it.
6. `docs/handkit/assembly/steps.json` as in pass 14 (the dossier draws the steps from it).
7. `FROZEN` written last, after every export above, as agreed.

## Sim (docs/handkit/sim)

Episodes in `episodes/*.json`, format v2 as now (links, hand_q_deg, ball pose per frame), plus,
per frame, when available:

1. `contacts`: `[{"link": "index_distal", "geom": "index_distal_pad", "p": [x, y, z], "n": [nx, ny, nz], "f_N": 3.2, "depth_m": 0.0004}]`
   (world frame, normal pointing from the hand into the ball). The film draws these as force
   arrows; the per-frame contact check compares the CAD pad to ball gap with `depth_m`.
2. `tendon_N`: `{"FDP2": 41.0, "EDC": 8.0, ...}` (tension per muscle unit or tendon).
3. `unit_q`, `unit_tau` (motor angle and torque per unit) if cheap.
4. `phase`: one of `track`, `preshape`, `close`, `give`, `hold` (the policy's own phase label).
5. Episode metadata `outcome.t_contact`, `outcome.t_close_onset` (time closure starts),
   `ball.kind`, `ball.radius`, and the pad compression the contact model allows
   (`pad_compression_mm`, per pad if it differs).
6. Statistics over the 100,000+ held-out catches in one file (`eval.json` or `eval_r5.json`):
   per condition bin (ball diameter, speed, spin, mass, approach angle): n, held, rate, ci95;
   histograms of closure onset minus contact (ms), aperture at contact / ball diameter, wrist
   give (deg), peak contact force (N); failure list by reason.
7. Human reference curves you used for the comparison (aperture vs time, closure onset), with
   the citation, so the film and the dossier plot the same numbers.

Missing items: the film shows only the overlays it has data for and says so in the README.
No episode stands on a bench or an arm in the render: the forearm is drawn alone (elbow cap,
dark background), so the episode's `static` list is ignored.

## FEA (docs/handkit/fea)

`results.json`, one row per critical part:
`{"part": "index_proximal_core", "load_case": "peak tendon force", "max_von_mises_MPa": 18.2, "yield_MPa": 50, "safety_factor": 2.7, "material": "PETG", "image": "maps/index_proximal_core.png", "field": "fields/index_proximal_core.json"}`
where `field` (optional) is per-vertex stress on the part mesh in its STL frame
(`{"vertices_mm": [...], "von_mises_MPa": [...]}`). With a field the render colours the part
itself (same view as the other sheets); with only an image it places your image; with neither
it prints the table.

## Electronics (handkit/actuator.json, docs/handkit/pcb)

1. `handkit/actuator.json`: motor, stage ratio, spool radius, torque-speed curve
   (`[[speed_rpm, torque_Nm], ...]` at the motor, 12 V), efficiency of the stage, mass, size,
   price, link. Missing: the dossier uses the SPEC 4T interim numbers and says so on the sheet.
2. `docs/handkit/pcb/board.json` with the R5 board: layers (outline, copper per layer,
   components with reference, footprint size and side), and the board's pose in the forearm
   (or a `board` object in the CAD GLB). The dossier draws each layer from it.

## Update 2026-11-27, after the switch to viaform-report

- FEA: `docs/handkit/fea` may also be a folder of ViaForm stress reports as `vf_stress_write`
  writes them (`<part>.json` plus `<part>.png`); the dossier reads both forms. Point
  `fea` in `handkit/render/handkit.report.json` at whichever you deliver.
- Sim: on the current episodes (files dated 2026-11-27 00:14) the contact truth check fails.
  In `tennis_catch` the ball sinks 3.2 mm into `thumb_metacarpal_shell` (t 0.55 s) and
  `middle_proximal_core` (t 0.56 s), both rigid; in `foam_catch` 98 of 160 frames sink 2.8 to
  3.0 mm into rigid shells and the palm chassis. Per frame values:
  `docs/handkit/render/dossier/episode_N_contact.json` after a run. The film stays blocked until the
  episodes keep the ball outside rigid parts (pads may compress up to 1.0 mm). If the sim's
  collision meshes differ from the CAD meshes, please export the CAD meshes to the sim or
  tell us the offset.

## Update 2026-11-28, interim_513c episodes

- CAD: the FDP anchor pin heads (`pin_ring_fdp_anchor`, `pin_little_fdp_anchor`,
  `pin_thumb_fpl_anchor`) stand about 1 mm proud of the surface the sim collides with; a held
  ball rests 1.1 mm into `pin_ring_fdp_anchor` for 62 frames of `catch_small`, which blocks its
  film. Sinking the heads flush would clear it.
- Sim: `palm_pad` compresses 2.8 to 2.9 mm on single impact frames (`catch_tennis`,
  `fail_thumb_bounce`) against the 2.0 mm the episodes declare. The `elbow` and `forearm`
  body origins sit at the elbow pivot, 317 mm behind the wrist, where the CAD puts its elbow
  frame at the wrist and its forearm is 274 mm; the render reads angles from orientations and
  places the hand from the palm and finger bodies, so this does not block anything, but a sim
  forearm of the CAD length would make the two agree. Body names `forearm` and `wrist_cross`
  are mapped to the CAD links `radius` and `carpus` in `handkit.report.json`.
