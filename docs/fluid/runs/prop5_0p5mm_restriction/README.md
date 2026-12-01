# prop5, 0.5 mm, thrust oscillation traced to the restriction of the strain rate (2026-11-30)

VF-49. The `propeller_bench` hover run of `prop5_0p5mm_sponge` swung between 0.5 and 1.8 N from
revolution to revolution (a period of 4 to 5 revolutions), with window halves 1.03 and 0.82 N.
This run finds the cause, fixes it in the refinement coupling (`multigrid.rs`, `couple.wgsl`)
and reruns the bench for 32 revolutions.

Files:

- `baseline_cubic_strain.case.json`, `baseline_cubic_strain.json`: the sponge-run case plus
  probes (axis, mid span, below and above the disk every 15 level 0 steps, a wake plane every
  112 steps), acoustics off, 16 revolutions, on the code before the fix. Its loads are the same
  as `prop5_0p5mm_sponge` to the printed digits.
- `prop5.case.json`, `prop5.json`: the same case on the fixed code, 32 revolutions, averaging
  over the last 12.8 (0.4 of the run, as before).

The result files keep everything but the probe samples and meshes (75 MB of probes). Both ran
with `target/<dir>/release/examples/case <case> <out dir>` on the GPU refined backend, Apple M5
Max: 6.21 M cells, 5 levels, finest 0.5 mm, 7183 and 14366 level 0 steps, 2216 s for 16
revolutions on the fixed code and 3887 s for 32.

## The three candidates

Starting vortex. With the probes the starting vortex is a ring that moves down the axis at
about 0.1 D per revolution; the swings do not follow it. In the baseline the thrust is low when
a large toroidal recirculation sits around the rotor: up to +10 to +17 m/s of upflow through the
outer disk (r 48 to 112 mm), and 15 to 38 m/s around and above the rotor out to 3 R. The ring
builds up, sheds and builds again. That flow is not possible from the rotor's own work: the
kinetic energy of the field (from the mid-plane slice, axisymmetric) reached 5.6 J for 2.67 J
of shaft work, and its downward momentum 0.44 N s for 0.091 N s of thrust impulse. Something
other than the rotor was putting energy and momentum into the fluid.

Wake crossing the interfaces. A run with the refinement boxes extended down the wake (level 1
to -7 D, level 2 to -4 D, level 3 to -2 D, level 4 to -0.5 D) made it worse: thrust from -0.05
to 2.12 N, power up to 56 W, 14.8 J of kinetic energy for 2.84 J of work, a 25 to 30 m/s jet.
More interface area in the turbulent wake meant more spurious energy, which pointed at the
coupling.

Under-resolved blades. The blades are 1.5 finest cells thick (`under_resolved`). The voxel
pattern of a 4-blade rotor repeats every quarter revolution, and the phase-locked
blade-passage part of the thrust is small and inconsistent; the dominant energy of the thrust
signal is at 0.23 per revolution. A blade effect cannot drive a 4 to 5 revolution period, so
the blades set the mean (below), not the swings.

## Isolating the defect

Momentum budgets (GPU tests, removed after use except the last one):

- A single-level spinning prop5 in a periodic box conserves momentum through the exchange
  force, and the field's kinetic energy stays below the shaft work.
- The same rotor in a 3-level hierarchy: once the wake reached the interfaces, the fluid gained
  60 to 120 % more momentum than the exchange impulse.
- An actuator disk (a volume force, no body) in a periodic 3-level hierarchy, 128 x 128 x 80:
  exact on a uniform grid and exact at `tau` 0.52; at `tau` 0.5005 with refinement the
  momentum gain runs away from the impulse after about 1500 steps and reaches 1.20 times it by
  step 5000 (75 % too much over the last tenth). The CPU hierarchy does the same (1.087 at step
  3600). The mass changes by only 3e-4. Moving the block faces only shifts the onset to when
  the jet's outflow crosses a face.
- Switching parts of the coupling: ghost strain rate set to zero loses momentum; restriction
  strain rate set to zero makes it swing; the restriction strain rate rescaled to a bounded
  norm makes it exact.

Cause: the parent cells of the restriction band took the strain rate `S` (the non-equilibrium
stress) from the same cubic as density and momentum, through 4 children per axis with weights
(-1, 9, 9, -1) / 16, 64 children in 3D. At `tau` near 1/2 (0.5000022 on level 0, about 0.50007
on the finest level here) the fine level carries grid-scale fluctuations of `S` in a turbulent
wake. The cubic's negative end weights hand them to the coarse cell amplified instead of
averaging them out, and the rebuilt coarse populations then carry momentum and energy the flow
never had. Lagrava et al. (2012) filter the non-equilibrium in the fine-to-coarse transfer for
this reason. Fix: `S` is now the plain mean of the cell's own 2 x 2 x 2 children; density and
momentum keep the cubic (it removed a pressure jump in the channel test). Same change on the
CPU (`restrict`) and the GPU (`restrict_band`).

After the fix the forced disk gains 1.0000 of its impulse at `tau` 0.5005 (mass change 6e-7),
1.0002 with the tall block, and 1.0052 at `tau` 0.50001 (the last tenth +3 %, a residual left
open). The spinning prop5 in the hierarchy then matches the exchange impulse within 0 to 11 %.
The regression test is `gpu_hierarchy_forced_jet_conserves_momentum` in `fluid/tests/gpu.rs`.

## Bench after the fix

| Revolution | Thrust N, before | Power W, before | Thrust N, after | Power W, after |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 0.82 | 13.0 | 0.86 | 13.3 |
| 2 | 0.61 | 26.5 | 1.06 | 28.4 |
| 3 | 0.47 | 28.3 | 0.77 | 27.4 |
| 4 | 0.93 | 31.7 | 0.85 | 29.3 |
| 5 | 1.00 | 31.9 | 0.96 | 30.3 |
| 6 | 1.22 | 35.0 | 0.83 | 28.3 |
| 7 | 1.62 | 40.9 | 0.74 | 27.1 |
| 8 | 1.83 | 42.1 | 0.83 | 28.3 |
| 9 | 1.45 | 34.8 | 0.94 | 29.6 |
| 10 | 0.82 | 27.6 | 0.91 | 28.9 |
| 11 | 0.66 | 27.1 | 0.89 | 28.4 |
| 12 | 1.29 | 34.9 | 0.93 | 29.1 |
| 13 | 1.40 | 33.0 | 0.93 | 29.3 |
| 14 | 0.66 | 26.5 | 0.87 | 28.5 |
| 15 | 0.50 | 23.4 | 0.79 | 26.9 |
| 16 | 1.33 | 30.1 | 0.78 | 26.7 |
| 17 | | | 0.78 | 26.6 |
| 18 | | | 0.79 | 26.8 |
| 19 | | | 0.83 | 28.0 |
| 20 | | | 0.92 | 29.7 |
| 21 | | | 0.91 | 29.6 |
| 22 | | | 0.95 | 30.1 |
| 23 | | | 0.98 | 30.1 |
| 24 | | | 0.87 | 28.3 |
| 25 | | | 0.84 | 27.6 |
| 26 | | | 0.84 | 27.5 |
| 27 | | | 0.92 | 28.3 |
| 28 | | | 0.94 | 28.0 |
| 29 | | | 0.82 | 27.2 |
| 30 | | | 0.77 | 26.7 |
| 31 | | | 0.78 | 27.2 |
| 32 | | | 0.98 | 29.8 |

Revolution means of the recorded series. After the first revolution, the spread of the per-revolution thrust fell from 0.47
to 1.83 N to 0.74 to 0.98 N (power 23 to 42 W to 26.6 to 30.3 W). A slow wander of about
+/- 12 % with a period of 5 to 8 revolutions is left; it is real turbulent wake unsteadiness at
this resolution or a remainder of the same coupling effect (see the open residual at `tau`
0.50001 above), not separated here.

Energy and momentum (mid-plane slice, axisymmetric): kinetic energy 0.60 J for 2.41 J of shaft
work at revolution 16 (5.6 J for 2.67 J before), 1.33 J for 4.81 J at revolution 31.4.
Downward momentum 0.048 N s for 0.077 N s of impulse at revolution 16 (0.44 for 0.091 before);
the single-slice estimate is noisy (0.04 to 0.21 N s later on), but it no longer runs away.
No toroidal recirculation through the disk.

Averaged window (last 12.8 revolutions, 51 blade passages): thrust **0.885 +/- 0.011 N** (sem),
power **28.46 +/- 0.18 W**, axis torque 0.0249 N m, CT 0.074, CP 0.099, **FM 0.143**.
Stationarity: thrust halves 0.903 and 0.866 N (**-4.1 %**), power 29.10 and 27.83 W
(**-4.4 %**), both within 5 %. The power flag still reads `not_stationary`, because the
standard error is now small (the difference is 4.1 standard errors); the 16-revolution run on
the fixed code had halves 0.915 and 0.819 N (-11 %) and 28.87 and 27.47 W (-5 %), so 32
revolutions is the length for this bench.

## Mean thrust against BEMT

BEMT gives 2.018 N and 22.7 W. The fix barely moves the mean (0.955 N and 28.9 W before,
0.885 N and 28.5 W after): the gap is not the oscillation. What the evidence says:

- The blades are 1.5 cells thick at 75 % radius, 20 cells of chord. A staircase profile that
  thin loses lift and gains drag, which is the observed sign: less than half the thrust for
  25 % more power, FM 0.14. The estimator asks for 0.19 mm cells to resolve the thickness.
- The load estimator also biases the numbers. On a single level in a periodic box, the
  Galilean-invariant force (`force`, used by the bench) reads the thrust about 5 % and the power
  18 to 20 % below the exchange force (`exchange_force`, which closes the momentum budget).
  This pushes the reported power down, so the true power gap to BEMT is larger, not smaller,
  and it explains only a few percent of the thrust.

Not settled: a finer blade (0.3 mm or below on the finest level, now that the hierarchy no
longer feeds energy into the wake) and the `force` against `exchange_force` bias on a moving
body.
