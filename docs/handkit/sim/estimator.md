# hk5 trajectory estimator (default since 2026-11-29)

The catch controller (`handkit/sim/py/hk5/catch.py`) predicts the ball path from the camera
model (`hk5/vision.py`, `Camera`). Since 2026-11-29 the default estimator is **BallFit**
with the **rolling freeze**; the earlier EKF stays available behind a flag. Study and
tuning: `docs/handkit/review/perception-study.md`.

| Flag | Default | Effect |
|---|---|---|
| `HK5_EST` | `fit` | `fit`: `BallFit`, batch Gauss-Newton MAP fit of p0, v0, log drag and a Magnus term c x v on every sample so far. `ekf`: `BallEKF` (position, velocity, drag, random-walk extra acceleration), the reference of every result before 2026-11-29. Any other value is refused at import. |
| `HK5_ROLL` | `1` with `fit`, `0` with `ekf` | After the plan freeze (`HK5_FREEZE_S`, 60 ms before the predicted contact) the pose stays and the contact time `t_c` follows the newest estimate (1); 2 adds one bounded pose step (`HK5_ROLL_STEP`); 0 is the fixed freeze. Setting it overrides the estimator's default. |
| `HK5_FIT_SKD`, `HK5_FIT_SC`, `HK5_FIT_ITERS` | 1.2, 0.2, 2 | BallFit priors (log drag sigma, Magnus 1/s per axis) and Gauss-Newton steps per frame. |

So `HK5_EST=ekf` alone reproduces the old model exactly; a run named before 2026-11-29
without flags was an EKF run.

Check: `cd handkit/sim/py && ../.venv/bin/python -m unittest test_estimator` (flag
defaults, refusal of an unknown estimator, BallFit end point 0.1 s ahead within 10 mm on a
noisy dragged ball). The default was checked seed by seed against the study's dc53ed5a run
(`runs/eval/pcdc_fit`, `HK5_EST=fit HK5_ROLL=1`): 12 of 12 held-out episodes identical.

## Held-out, CAD 7e0462dd (CANDIDATE, snapshot `runs/cad_snap/7e0462dd4bfb`)

2000 throws from seed 1e9, policy tca9 (trained with the EKF), 95 % intervals: Wilson for a
rate, paired over the same seeds for a difference.

| Estimator | Catch | 95 % | Bounces | Misses | Run |
|---|---|---|---|---|---|
| BallFit + rolling freeze (default) | **40.15 %** | 38.0 to 42.3 | 969 | 141 | `e7e0_fit_tca9` |
| EKF (`HK5_EST=ekf`) | 30.80 % | 28.8 to 32.9 | 1066 | 224 | `e7e0_ekf_tca9` |

Default minus EKF: +9.35 points (paired 95 %: +7.5 to +11.2). On dc53ed5a the same policy
gave 41.30 % and 32.40 %: 7e0462dd costs 1.15 points with BallFit (paired 95 %: 0.4 to 1.9,
the same seeds), so the drop is the CAD, not noise.

Retraining with BallFit (tca9 was trained with the EKF): `tbf7`, CEM 8 iterations from
tca9 on 7e0462dd with BallFit (population 20, 40 training throws, palm objective, the tpcf
recipe), held-out 41.15 % (95 %: 39.0 to 43.3), +1.00 point over tca9 (paired 95 %: -0.25
to +2.25). The interval holds zero: not kept, tca9 stays the policy. The study's tpcf
(same recipe, trained on d420e8f4) gives 39.00 % here (-1.15, paired -2.37 to +0.07).

| Policy (BallFit) | Catch | 95 % | Run |
|---|---|---|---|
| tca9 (kept) | 40.15 % | 38.0 to 42.3 | `e7e0_fit_tca9` |
| tbf7 (retrained on 7e0462dd) | 41.15 % | 39.0 to 43.3 | `e7e0_fit_tbf7` |
| tpcf (retrained on d420e8f4) | 39.00 % | 36.9 to 41.2 | `e7e0_fit_tpcf` |

## Held-out, CAD e4c3ee5b (CANDIDATE, snapshot `runs/cad_snap/e4c3ee5b29bb`)

tca9, BallFit default, 2000 throws from 1e9: **39.95 %** (95 %: 37.8 to 42.1), run
`e4c3_fit_tca9`; against dc53ed5a -1.35 points (paired 95 %: 0.6 to 2.1), against
7e0462dd -0.20 (paired -0.6 to +0.2). The loss since dc53ed5a is the thumb_proximal cord
seats standing 1.7 mm proud of the pad (paired lost throws, first contact, and a swap of
the dc53ed5a thumb_proximal.stl that wins back a net 21 of 27 throws): CAD request in
`docs/handkit/sim/cad_requests.md`, item 21.

## Held-out, CAD a92a2dc6 (CANDIDATE, snapshot `runs/cad_snap/a92a2dc653f7`)

tca9, BallFit default, 2000 throws from 1e9: **41.15 %** (95 %: 39.0 to 43.3), run
`a92a_fit_tca9`. Paired: against dc53ed5a -0.15 point (95 %: -0.64 to +0.34, the loss is
gone), against e4c3ee5b +1.20 (+0.50 to +1.90). thumb_proximal first contacts are back
to 155 of 2000 (dc53ed5a 154). The CAD fixed the thumb_proximal seats (item 21 closed).
