# HandKit strength (FEA)

Every printed part of HandKit is stress-tested by ViaForm's own solver on its real STL, with load
cases inferred from the CAD assembly file. No case is placed by hand and no AI is involved: the
rules are in `docs/generative/STRESS.md`, and each part's report lists what was inferred and why.

## Files

- `load_cases.md`: the loads, their sources and the materials (with references).
- `handkit_params.json`: the same in machine form (tendon forces, hits, infill, rules per part).
- `results.json`: per part and per case: max von Mises (MPa, and the raw peak at loaded voxels),
  interlayer index, safety factor, failure mode, critical location, max displacement and where,
  each case tagged `primary`, `bending` or `impact` (see below).
- `r5/<part>.json`: the full report of each part (voxel, fill, infill share, bores, every
  inferred fixture and load, every case). `r5/<part>.png`: safety map (1/SF, worst case, the
  critical point ringed). `r5/<part>_von_mises.png`: von Mises map. `r5/results.json`: the
  CLI's own summary.
- `cad_requests.md`: the parts under SF 2, with fix hints, for the CAD workstream.

## Rerun

```sh
cargo build --release -p viaform-generative --bin viaform-fea
./target/release/viaform-fea docs/handkit/cad/assembly.json --auto \
    --params docs/handkit/fea/handkit_params.json --out docs/handkit/fea/r5 --threads 4
```

Exit code 0 when every part keeps SF 2, 1 when some part is under it, 2 bad input, 3 a part
could not be solved. One part takes 10 s to 3 min on four threads. Add `--part NAME` to run one.

## Run of 2026-11-27 (R5 parts, before FROZEN)

The CAD workstream was still re-exporting `docs/handkit/cad/parts/` (it vanished twice during
runs), so this run read a copy of the parts and assembly taken at 11:36 once they had been stable
for two minutes. Rerun when `docs/handkit/cad/FROZEN` appears.

Model: voxels of 0.30 to 0.85 mm (about 250,000 per part), PETG / TPU 95A with FDM layer
anisotropy, 1.2 mm solid skin over 15 % PETG or 20 % TPU infill (spools solid), linear elastic.
32 parts checked (mcp_ligament skipped as a flexible strap, fit_coupon as a print coupon).

Result: 30 of 32 parts are under SF 2 in some case; 23 are under 2 in a primary case. Only the
forearm sleeve (2.15) and the wrist skin (3.04) pass everything; the four spools and the PRO
coupler sit at 1.6 to 1.8.

| Part | Material | Min SF (all cases) | Governing case | Min SF (primary) | Voxel mm | Fill |
|---|---|---|---|---|---|---|
| elbow_cap | PETG | 0.03 | drop 1 m on the elbow cap | 0.17 | 0.77 | 1.00 |
| palm_pad | TPU 95A | 0.03 | ball 150 g 9 m/s | - | 0.45 | 1.01 |
| palm | PETG | 0.05 | ball 150 g 9 m/s | 0.31 | 0.57 | 1.00 |
| thumb_metacarpal | PETG | 0.05 | ball 150 g 9 m/s | 0.31 | 0.37 | 0.99 |
| little_proximal | PETG | 0.05 | ball 150 g 9 m/s | 0.25 | 0.30 | 1.00 |
| middle_proximal | PETG | 0.06 | ball 150 g 9 m/s | 0.24 | 0.37 | 0.99 |
| index_proximal | PETG | 0.07 | ball 150 g 9 m/s | 0.28 | 0.37 | 1.00 |
| ring_proximal | PETG | 0.07 | ball 150 g 9 m/s | 0.28 | 0.35 | 1.00 |
| forearm_frame | PETG | 0.10 | tendon wdv_radial 129 N (home) | 0.10 | 0.85 | 1.00 |
| thumb_proximal | PETG | 0.10 | ball 150 g 9 m/s | 0.88 | 0.33 | 1.00 |
| little_middle | PETG | 0.10 | tendon edc 34 N (power_grasp) | 0.10 | 0.30 | 1.00 |
| thenar_pad | TPU 95A | 0.22 | ball 150 g 9 m/s | - | 0.30 | 1.00 |
| middle_distal | PETG | 0.24 | ball tennis 58 g 9 m/s | 0.66 | 0.30 | 0.99 |
| ring_distal | PETG | 0.25 | ball tennis 58 g 9 m/s | 0.63 | 0.30 | 1.00 |
| little_distal | PETG | 0.27 | ball tennis 58 g 9 m/s | 0.41 | 0.30 | 1.01 |
| middle_middle | PETG | 0.28 | ball tennis 58 g 9 m/s | 0.75 | 0.31 | 1.00 |
| thumb_distal | PETG | 0.28 | ball tennis 58 g 9 m/s | 0.34 | 0.30 | 1.00 |
| index_distal | PETG | 0.30 | ball tennis 58 g 9 m/s | 0.69 | 0.30 | 0.99 |
| ring_middle | PETG | 0.31 | ball tennis 58 g 9 m/s | 0.34 | 0.30 | 1.00 |
| carpus | PETG | 0.31 | tendon epl 138 N (power_grasp) | 0.31 | 0.32 | 1.01 |
| index_middle | PETG | 0.35 | ball tennis 58 g 9 m/s | 0.61 | 0.30 | 0.99 |
| ring_tip_pad | TPU 95A | 0.57 | fall 1 m on the fingertips | - | 0.30 | 1.02 |
| middle_tip_pad | TPU 95A | 0.58 | fall 1 m on the fingertips | - | 0.30 | 1.01 |
| little_tip_pad | TPU 95A | 0.98 | ball tennis 58 g 9 m/s | - | 0.30 | 0.99 |
| index_tip_pad | TPU 95A | 1.00 | fall 1 m on the fingertips | - | 0.30 | 1.01 |
| thumb_tip_pad | TPU 95A | 1.05 | ball tennis 58 g 9 m/s | - | 0.30 | 1.00 |
| spool_pro_coupler | PETG | 1.60 | pronation torque at stall 1.8 N m | 1.60 | 0.30 | 1.03 |
| spool_single | PETG | 1.64 | tendon fdp_index 138 N (home) | 1.64 | 0.30 | 0.99 |
| spool_wrist | PETG | 1.71 | tendon wfx_flexor 129 N (home) | 1.71 | 0.30 | 0.97 |
| spool_loop | PETG | 1.82 | tendon opp_reposition 138 N (home) | 1.82 | 0.30 | 0.98 |
| forearm_sleeve | PETG | 2.15 | screw_forearm_sleeve_2 preload | 2.15 | 0.74 | 1.00 |
| wrist_skin | TPU 95A | 3.04 | press 20 N | - | 0.71 | 1.00 |
| mcp_ligament | - | - | skipped: flexible TPU strap (assembly: flexible): a linear solid model with a guessed bed-face hold does not apply; it works in tension along its length | - | - | - |
| fit_coupon | - | - | skipped: print test coupon, carries no load | - | - | - |

Case kinds:
- primary: a tendon at peak pull (138 N motor tendons, 128.6 N wrist tendons, 69 N ORL loops) at
  every site it passes on the part, in the home and power grasp poses; a joint pin pushed along
  the part (128.6 N); screw and insert preload (300 N); the pronation torque on the coupler.
  These are the loads the hand really puts on the part.
- bending: a joint pin pushed across the part and the 20 N press.
- impact: balls, drops and falls as quasi-static peak forces.

Why the bending and impact figures are pessimistic: the part is held rigidly at its proximal pin,
so a load across it is carried as a cantilever; in the hand the joint turns and the tendon and the
joint stop share that moment. A 150 g ball at 9 m/s (551 N) on a finger held rigid at its knuckle
is the worst case of all, which is why it governs most phalanges. They still count: a hand that
meets them has margin, and the tendon-site figures already fail without them.

What the numbers cannot tell (see `docs/handkit/GAPS.md`, FEA lines): no contact sliding, no
plasticity or TPU hyperelasticity (pads under SF 2 are a strain screen, not a rejection), infill
power laws not measured on HandKit prints, no dynamic amplification.
