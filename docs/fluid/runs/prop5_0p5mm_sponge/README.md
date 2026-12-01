# prop5, 0.5 mm, 16 revolutions, long domain and absorbing layer (2026-11-30)

`prop5.json` (result) and `prop5.case.json` (case): the `propeller_bench` template after VF-49's
absorbing layer, run with

    target/vf49-sponge/release/examples/case <prop5 only>.json docs/fluid/runs/prop5_0p5mm_sponge \
      --set cells_per_diameter=264 --set levels=5 --set revolutions=16 --set fwh='"solid"'

where `<prop5 only>.json` is `docs/fluid/examples/prop5_vs_51466.json` with the prop5 entry of
`compare` folded into `params` (one case). GPU refined backend, Apple M5 Max.

Domain: 7 D across, 11 D of wake and 3 D ahead (926.6 x 926.6 x 1853.2 mm), far-field faces
lined with a 1.5 D absorbing layer (12 level 0 cells of 16 mm, strength 0.1, velocity target
averaged over 100 level 0 steps, 1.22 ms). 6.21 M cells (level 0: 58 x 58 x 116 = 390 k), 7183
level 0 steps, 1951 s wall.

Baseline: `baseline_old_domain.case.json`, the same case on the old box (4 D across, 4 D of wake,
2 D ahead) with the old density-only sponge (`"sponge": {"velocity": "none"}`, the behaviour
before this change). 5.91 M cells (level 0: 33 x 33 x 50 = 54 k). It **diverged after 4690
steps** (revolution 10.7, `diverged`), so it has no result file; its per-revolution thrust below
is the mean of the instantaneous progress samples (5 to 7 per revolution), the long-box column
the mean of the recorded series (about 150 samples per revolution).

| Revolution | Thrust N, old box | Power W, old box | Thrust N, long box + layer | Power W, long box + layer |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 0.99 | 16.0 | 0.82 | 13.0 |
| 2 | 0.57 | 26.4 | 0.62 | 26.5 |
| 3 | 0.38 | 27.7 | 0.47 | 28.3 |
| 4 | 0.95 | 33.7 | 0.93 | 31.7 |
| 5 | 1.27 | 34.3 | 1.00 | 31.9 |
| 6 | 1.66 | 39.9 | 1.22 | 35.0 |
| 7 | 2.02 | 41.4 | 1.62 | 40.9 |
| 8 | 1.83 | 37.1 | 1.84 | 42.1 |
| 9 | 1.61 | 34.8 | 1.45 | 34.8 |
| 10 | 1.52 | 38.1 | 0.82 | 27.6 |
| 11 | 1.24 (diverged at 10.7) | 30.8 | 0.66 | 27.1 |
| 12 | | | 1.29 | 34.9 |
| 13 | | | 1.40 | 33.0 |
| 14 | | | 0.66 | 26.5 |
| 15 | | | 0.50 | 23.4 |
| 16 | | | 1.33 | 30.1 |

Averaged window (last 6.4 revolutions, 25 blade passages): thrust **0.955 +/- 0.078 N** (sem),
power **28.9 +/- 0.87 W**, axis torque 0.0253 N m, CT 0.079, CP 0.100, **FM 0.158**.
Stationarity: thrust halves 1.03 and 0.82 N (-22 %, 1.4 standard errors of the difference),
power 30.8 and 26.8 W (-14 %, 2.4 standard errors), both under the check's 3, so no
`not_stationary` warning (the only warning is the blade thickness, 1.5 finest cells,
`under_resolved`). The check passes because the swings are large against the window,
not because the loads are flat: read the per-revolution table, not only the flag.

Final mid-plane slice: no recirculation from the faces any more. The jet runs at -10 to -16 m/s
from 1 D to 3 D below the rotor (-12.1 m/s on the axis at 3 D) and its front is between 4 D
(-7.9 m/s) and 5 D (-1.3 m/s) after 88 ms; the bottom face, 11 D down, sees at most 0.07 m/s,
the flow next to the side faces at most +0.07 m/s (it was +0.79 m/s up the sides and 2.2 m/s
in through the top in the 0.3 mm run on the old box), 0.23 m/s through the top.

What this does not settle: the thrust still swings from revolution to revolution (0.5 to 1.8 N,
a period of 4 to 5 revolutions), with the wake nowhere near a face, so it is not the boundary.
The same swings are in the old-box runs before their collapse (0.3 mm: 2.0 N at revolution 6,
1.3 N at 7, 2.06 N at 10). Candidates, not yet separated: the starting wake still forming (a
16-revolution run sees only about 4.5 D of wake), the wake crossing the nested level interfaces
around the rotor, and the blades at 1.5 cells thick. Next: 32 or more revolutions, and a run
with wider refinement boxes down the wake.

Settled on 2026-11-30 in `prop5_0p5mm_restriction`: the swings came from the restriction of the
strain rate in the refinement coupling, not from the wake or the blades.
