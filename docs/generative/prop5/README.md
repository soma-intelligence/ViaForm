# prop5: a generative quiet propeller for the 5-inch quad

Card VF-46. Spec: [`docs/specs/2026-11-28-prop5-design.md`](../../specs/2026-11-28-prop5-design.md).
Code: `generative/src/prop/` and `generative/examples/prop5.rs`. Every number below comes from
[`results.json`](results.json) of the full run (`run.complete` true, seed 20261128). Rounding:
power to 0.01 W, thrust to 0.01 N, dBA to 0.1 dB, FM to 0.001, ratios to 3 decimals, shares
and gains to 0.1 %. Differences are computed from the unrounded values.

Case: `drone5` quad of about 823 g (hover thrust 2.018 N per motor), XING2 2306 1755KV on a 6S
21700 pack, frame disc 131.8 mm with a 6.8 mm height band over the motor bell.

## 1. Result in one table

The chosen design is a 5-blade rotor, D 131.5 mm (5.18 in), SD8000 sections from root to tip.
It is compared with two models of the Gemfan 51466, because the real 51466 geometry is not
known (section 3):

- **51466 identified**: chord scale and pitch offset fitted so that the model reproduces the
  measured iFlight bench point exactly (ruling R8). This is the reference of the optimiser.
- **51466 estimated**: published dimensions with an estimated chord, not fitted (ruling R19).
  It misses the bench point (thrust +58.1 %) but has a hover FM typical of a stock prop.

| Quantity (one motor, hover 2.018 N unless stated) | prop5 chosen | 51466 identified | 51466 estimated |
|---|---|---|---|
| Blades, diameter | 5, 131.5 mm | 3, 131.8 mm | 3 |
| Hover rpm | 9,780 | 14,233 | 10,012 |
| Hover battery power (W) | **35.20** | 70.57 | 40.42 |
| Hover shaft power (W) | 22.71 | 50.34 | 26.90 |
| Figure of merit FM | 0.692 | 0.311 | 0.583 |
| Hover throttle | 0.294 | 0.430 | 0.304 |
| Hover battery current (A) | 1.64 | 3.31 | 1.89 |
| Hover tip Mach | 0.198 | 0.289 | 0.203 |
| dBA at 1 m, theta 135 deg, one rotor | **52.7** | 67.2 | not computed |
| dBA at 10 m, theta 135 deg, one rotor | **30.8** | 45.4 | not computed |
| Quad (4 rotors) dBA at 1 m / 10 m, theta 135 deg | **58.7 / 36.8** | 73.3 / 51.5 | not computed |
| Full-throttle thrust on the 6S pack (N) | **16.02** (1633 g) | 10.75 (1096 g) | not computed on the pack |
| Full-throttle battery power (W), rpm | 591.01, 27,064 | 485.98, 28,872 | |
| Full-throttle tip Mach | 0.548 | 0.586 | |
| dBA at 1 m, theta 135 deg, full throttle | 81.6 | 92.2 | |
| Broadband stall share / low-Re share at hover | 0.0 / 1.0 | 1.0 / 1.0 | |
| Material that passes the structure check | **PA66-GF30** (moulded) | none (R14) | |
| Rotor mass from the mesh | **6.20 g** in PA66-GF30 | 1.80 g in PC (aero-equivalent mesh) | |
| Frame fit (band -3.0 to +3.8 mm, r <= 65.9 mm) | ok (z -3.0 to +3.0 mm, r 65.75 mm) | fails (z min -3.78 mm) | |

theta is measured from the rotor axis (thrust up), so 135 deg is 45 deg below the disc plane,
the objective observer. Masses: mesh volume 4561.4 mm^3 (hub included) times 1360 kg/m^3 for
the chosen rotor (5.25 g in PA-CF at 1150 kg/m^3), 1498.3 mm^3 times 1200 kg/m^3 for the
baseline.

### Power: shaft and battery

Shaft power and FM come from the BEMT. Battery power is the electrical power drawn from the
pack, through a motor and pack model: KV 1755 rpm/V, Rm 76.4 mOhm, ESC efficiency 0.95, 6S at
22.2 V nominal with sag. Two inputs of that model are estimates, not data: no-load current
i0 = 1.5 A and pack internal resistance r_int = 0.090 ohm. Every "power" in this README is
battery side unless it says shaft. The full-throttle point is where motor torque equals prop
torque at throttle 1 on the sagging pack (pack voltage 18.77 V for the chosen rotor, 19.34 V
for the identified baseline), so full-throttle numbers lean on the r_int estimate more than
the hover numbers do. On the 24 V bench supply of the iFlight table the identified baseline
gives the measured 16.19 N; on the modelled pack it gives 10.75 N.

### The honest gain

The identified baseline reproduces the measured full-throttle point, but to do so its chord
scale s = 0.581 and pitch offset +2.41 deg lump the unknown geometry and the model bias
together. At hover that rotor is stalled: FM 0.311, broadband stall share 1.0. Spec section 2
expects FM 0.5 to 0.6 for a stock 5-inch prop. Gains quoted against the identified baseline are
therefore inflated. The estimated baseline has a plausible hover FM (0.583) but misses the bench
point by +58.1 % in thrust, so it is not the real prop either.

| Hover gain of prop5 | against identified 51466 | against estimated 51466 |
|---|---|---|
| Battery power | -50.1 % | -12.9 % |
| Shaft power | -54.9 % | -15.6 % |
| dBA at 1 m, theta 135 deg | -14.6 dB | not computed |

The realistic hover power saving lies between 12.9 % and 50.1 %, and nearer the lower end if
the real 51466 hovers at FM 0.5 to 0.6 like other stock props. A thrust-stand hover point of a
real 51466 on this motor would settle it. The noise reduction of 14.6 dB is also measured
against the stalled baseline; part of it is the stall itself (section 6), which a real 51466
may show less of at hover. The noise of the estimated baseline was not computed in this run.

Full-throttle thrust is 49.0 % above the identified baseline on the same pack model, but it is
not free: the chosen rotor draws 591.01 W at full throttle against 485.98 W. It loads the motor
harder and turns slower (27,064 rpm against 28,872 rpm), at a lower tip Mach.

## 2. "Thrust multiplied": what physics allows

Momentum theory gives the least power any rotor of disc A needs to hover at thrust T:
P_ideal = T^1.5 / sqrt(2 rho A). FM = P_ideal / P_shaft.

| | prop5 chosen | 51466 identified |
|---|---|---|
| Disc diameter (m), area (m^2) | 0.1315, 0.01358 | 0.1318, 0.01364 |
| P_ideal at 2.018 N (W) | 15.72 | 15.68 |
| Hover shaft power (W), FM | 22.71, 0.692 | 50.34, 0.311 |
| Ceiling at FM = 1: hover power gain still possible (1 - FM) | 30.8 % | 68.9 % |
| Ceiling at FM = 1: thrust ratio at equal shaft power ((1/FM)^(2/3)) | 1.278 | 2.176 |

- The real limit is the FM = 1 ceiling at the design's own disc. For the chosen rotor it is a
  thrust ratio of 1.278 at equal shaft power, or 30.8 % less hover power. No design inside this
  disc can do better than an ideal actuator disc; the remaining headroom of the chosen rotor at
  hover is 1 - FM = 30.8 %, and a real rotor with profile drag and tip loss can recover only
  part of it.
- Measured at the identified baseline's hover power, the chosen rotor gives 1.748 times the
  hover thrust (at 12,848 rpm, battery power equal) and 1.741 times (at 12,822 rpm, shaft power
  equal). That large ratio exists only because the identified baseline is so inefficient
  (FM 0.311): against it the FM = 1 ceiling is 2.176.
- The FM-based figures (FM2/FM1)^(2/3) = 1.703 (equal discs) and 1.700 (with the area ratio
  0.995) are estimates, not bounds: FM changes with thrust, and the measured 1.748 exceeds them.
  Against the estimated baseline (FM 0.583) the same estimate is (0.692/0.583)^(2/3) = 1.121,
  computed here from the two FMs in `results.json`.
- Thrust cannot be multiplied at equal power beyond the ceiling. Against a stock prop at FM
  0.5 to 0.6 the estimate (0.692/FM_stock)^(2/3) gives about 1.10 to 1.24 times the thrust at
  equal power; only a larger disc moves the ceiling itself (section 9).

## 3. Method

1. **Polars** (`scripts/prop_polars.py`, `prop/polar.rs`): NeuralFoil (a network trained on
   XFOIL runs) for E387, SD7037, S1223, Clark Y, SD8000, GOE 417a and NACA 4412, Re 10k to 300k
   (12 values, log spaced), alpha -10 to +20 deg, Ncrit 7, with trailing-edge displacement
   thickness for BPM. Beyond the table, a Viterna and Corrigan flat-plate post-stall blend.
   The Re grid has no exact 100k and 200k value; the validation interpolates (section 5). A
   lookup where the NeuralFoil confidence is under 0.8 is flagged as extrapolated (R4), and an
   outboard hover station with such a lookup is a constraint violation.
2. **BEMT** (`bemt.rs`): Ning's single-equation solver per station (bracketed), Prandtl tip and
   hub loss, Glauert-Buhl high induction, Snel rotational augmentation inboard.
3. **Motor and pack** (`motor.rs`): as above. Infeasible hover (throttle above 1) is an error,
   not a clipped value (R9).
4. **Acoustics** (`acoustics.rs`): tonal noise by FW-H Farassat 1A in the time domain (steady
   loading and thickness, harmonics 1 to 20 of the shaft frequency, each blade at its own
   azimuth), broadband by BPM 1989 (turbulent boundary layer trailing edge, separation, tip
   vortex, bluntness, laminar vortex shedding reported). A-weighting IEC 61672, ISO 9613-1
   absorption at 10 m, quad as 4 incoherent rotors (+6.0 dB).
5. **Structure** (`structure.rs`): blade as a coupled 4-dof bending beam in the rotor frame
   with the product of inertia (R13), centrifugal stiffening, section properties from the real
   airfoil polygon with the hub thickening of R12, at the full-throttle loads. Pass: safety
   factor 2 on yield, tip deflection under 5 % of R, Campbell margin at least 0.10 to the 1P to
   6P lines at full throttle (margin = |f - nP| / f), flutter screen k >= 0.25.
6. **Geometry and loft** (`blade.rs`, `loft.rs`): Bezier chord and twist, root and tip airfoil
   blend, t/c, tip sweep and rake from r/R 0.85, hub thickening, uneven blade azimuths for
   B >= 4 rebalanced exactly (R5: B <= 3 stays evenly spaced). Watertight mesh with an M5 bore,
   13 mm hub, 6 mm thick, trailing edge opened to 0.3 mm.
7. **Optimiser** (`optimize.rs`): differential evolution with integer and categorical
   variables (19 variables), one seeded run per blade count B = 2 to 6 and per weight
   w = k/6, k = 0 to 6 (35 runs, 150 generations of 60), then Nelder-Mead (300 evaluations).
   Objective (R16): J = w P/P_ref + (1 - w) 10^((dBA - dBA_ref)/20), refs = identified 51466
   hover. Constraints: hover feasible, full-throttle thrust at least the identified 51466's
   10.75 N, structure pass in one material, tip Mach under 0.6, no hub overlap, balance, no
   extrapolated outboard station, loft guards and the frame band (R15). Every run's best design
   is re-evaluated at full acoustic settings. Pick: lowest hover dBA among feasible designs
   within 2 % of the lowest hover power.

The chosen design came from the B = 5, w = 0 run (noise only). It also has the lowest hover
power of all 35 designs, so it dominates the whole set.

Chosen geometry (from `results.json` `chosen.geometry`): blades at 0, 65.9, 142.8, 213.0 and
283.1 deg; twist 20.2 deg at the hub falling to 14.8 deg at the tip; chord peak 12.6 mm near
r 25 to 30 mm, 8 mm at the tip; t/c 0.118 root, 0.100 tip; hub thickening tc_hub 0.392 ramping
out to r/R 0.475; tip sweep 30.7 deg and rake +0.56 mm.

![Chosen blade](blade_chosen.png)

![Baseline blade](blade_baseline.png)

The identified baseline peaks at about 7.4 mm chord (from its Bezier law in `results.json`),
close to a real 51466, but s and the pitch offset absorb model bias: this is an
aero-equivalent geometry, and no claim is made that the true chord is narrower.

## 4. Curves against rpm

Each curve runs from the rotor's hover rpm to its full-throttle rpm on the pack.

![Thrust against rpm](thrust_vs_rpm.png)

![Battery power against rpm](battery_power_vs_rpm.png)

![dBA against rpm](dba_vs_rpm.png)

The legend box covers the last part of the upper curve in the three plots (chosen thrust above
about 16 N, chosen power near 590 W, baseline dBA above about 89 dBA); the end values are in
the table of section 1.

## 5. Validation

| Check | Result | Target | Met |
|---|---|---|---|
| E387 polar, Re 100k, linear range -3 to 8 deg (UIUC LSAT vol. 5, 10 points) | cl max error 0.111 (mean 0.058); cd mean error 26.0 % (max 41.9 %) | cl 0.1, cd 20 % | no |
| E387 polar, Re 200k | cl max error 0.065 (mean 0.039); cd mean error 11.8 % (max 20.8 %) | cl 0.1, cd 20 % | yes |
| UIUC static, APC Free Flight 4.2 x 4 (measured geometry) | CT mean -20.1 % (max 21.5 %); CP mean -23.6 % (max 36.7 %) | CT 10 %, CP 15 % | no |
| UIUC static, GWS Direct Drive 5 x 4.3 | CT mean -19.1 % (max 28.7 %); CP mean +0.9 % (mean abs 8.3 %, max 15.9 %) | CT 10 %, CP 15 % | CT no, CP yes on the mean |
| 51466 estimated vs iFlight 24 V point (36.21 A, 869 W, 1651 g) | thrust +58.1 %, power +47.0 % | 10 %, 15 % | no |
| 51466 identified (R8) | residuals -4e-9 thrust, -6e-9 power at 35,159 rpm | fit, not a validation | |
| Gutin vs FW-H loading term (compact station, B 2, tip Mach 0.3) | worst 0.0002 dB over harmonics | agree | yes |
| BPM vs NASA RP-1218 appendix D tables D2 and D3 (NACA 0012) | D2 0.006 dB, D3 0.19 dB | match | yes |
| Beam vs closed-form uniform cantilever (PC, 8 x 1.5 x 90 mm) | flap1 5e-8, flap2 2e-6, torsion1 2.6e-4 relative | match | yes |

- **Polar (Re 100k).** NeuralFoil misses at Re 100k, the side of the grid nearest the hover
  Reynolds numbers, and the Re interpolation between grid values adds to it. Hover stations
  here run below Re 4e4, where NeuralFoil itself has no wind-tunnel check.
- **BEMT (R7).** On two small props with measured geometry, CT is about 20 % low on both, CP
  is 24 % low on one and within 1 % on the other. Because both designs and the identified
  baseline run through the same model, the bias partly cancels in comparisons, but absolute
  thrust and power carry this uncertainty.
- **Identification (R8).** The identified baseline is a fit to one point, so it reproduces it
  exactly; it validates nothing. The polars are never tuned.
- **BPM (R3).** The check is against the BPM report's own tabulated cases, not only a scaling
  law self-consistency (the scaling asserts in the tests are plumbing checks). The comparison
  with published small-rotor measurements planned in spec section 6 (for example the DJI 9450
  rotor of Zawodny et al. 2016) was not done; the expected absolute uncertainty of plus or
  minus 3 to 5 dB in the spec is not verified here.
- **Beam.** The structure solver reproduces the closed form; the load path and section model
  are not checked against a test.

## 6. Noise

Hover, one rotor, 1 m and 10 m:

| theta (deg) | chosen 1 m | chosen 10 m | chosen quad 1 m / 10 m | baseline 1 m | baseline 10 m | baseline quad 1 m / 10 m |
|---|---|---|---|---|---|---|
| 90 (disc plane) | 48.3 | 26.4 | 54.3 / 32.4 | 63.5 | 42.8 | 69.6 / 48.8 |
| 135 (objective) | 52.7 | 30.8 | 58.7 / 36.8 | 67.2 | 45.4 | 73.3 / 51.5 |
| 180 (on axis, below) | 53.8 | 31.9 | 59.9 / 38.0 | 68.7 | 46.9 | 74.7 / 52.9 |

Split at 1 m, theta 135 deg: chosen tonal 27.8 dBA, broadband 52.6 dBA; baseline tonal 55.6
dBA, broadband 66.9 dBA. The worst angle of the three is on axis (180 deg) for both. On axis
the steady-loading tone vanishes (tonal about -86 dBA), as theory says.

![Hover spectrum, chosen](hover_spectrum_chosen.png)

![Hover spectrum, baseline](hover_spectrum_baseline.png)

- The baseline's loudest tone is its blade-passing frequency (711.6 Hz, 56.5 dB). The chosen
  rotor's uneven spacing moves tonal energy to shaft harmonics: its loudest tone is at 326 Hz
  (33.5 dB), the blade-passing tone at 815 Hz is 14.6 dB. Both spectra are broadband-dominated
  above 2 kHz.
- **The main physical reason for the drop is stall.** The share of broadband energy from
  stalled segments goes from 1.0 (baseline) to 0.0 (chosen). A blade that hovers at moderate
  alpha avoids separation noise, and the lower hover rpm (9,780 against 14,233) lowers every
  source.
- **Tonal level is a lower bound.** Only steady loading and thickness are modelled: no unsteady
  loading from the arm under the disc, no inflow turbulence or ingestion, no installation
  effects, no motor noise. Real hover tones, above all the higher harmonics, are louder.
- **Broadband absolute level is extrapolated for every 5-inch prop** (R10, R11). BPM is fitted
  above Re 4e4 and every hover segment of the chosen rotor and of the baseline is below it
  (low-Re share 1.0 for both; across the 35 designs it ranges from 0.015 to 1.0). The stall
  share uses NeuralFoil boundary-layer thickness, the approach of Zawodny et al. 2016 with
  XFOIL inputs. The ranking between designs is more trustworthy than the absolute dBA.
- The quad is 4 incoherent rotors at the same distance (+6.0 dB), a simplification.

### Toroidal (loop) tips

A toroidal tip joins two blades, or the tip of one blade to its root, in a closed loop, which
removes the free tip and its vortex. MIT Lincoln Laboratory published such a propeller for
small drones and reported a lower perceived noise in the audible band in its own tests at
comparable thrust; independent measurements are few, and how much of the reduction comes from
the loop itself rather than a different rpm, loading or blade area is not settled. Efficiency
claims are weaker than the noise claims. BEMT cannot model a closed loop (no free tip, strong
blade-to-blade interference), so it is outside this optimisation; no number here relies on
those claims. Testing one would need a printed rotor on a thrust stand with a microphone, or a
blade-resolved CFD, neither available here.

## 7. Structure

Full-throttle loads, chosen rotor (27,064 rpm) and identified baseline (28,872 rpm):

| Material | chosen max stress (MPa) | SF | tip defl. / R | Campbell margin | flutter k | pass | baseline max stress (MPa) | SF | tip defl. / R | Campbell margin | flutter k | pass |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| PA66-GF30 (moulded) | 53.2 | 2.07 | 1.53 % | 0.100 | 0.717 | **yes** | 315.4 | 0.35 | 4.04 % | 0.047 | 0.300 | no |
| PA-CF FDM (printed) | 50.2 | 1.49 | 1.92 % | 0.005 | 0.638 | no | 319.5 | 0.23 | 4.91 % | 0.069 | 0.267 | no |
| PC (moulded) | 50.9 | 1.18 | 2.17 % | 0.058 | 0.392 | no | 318.5 | 0.19 | 5.17 % | 0.058 | 0.166 | no |

Pass needs SF >= 2, deflection < 5 %, margin >= 0.10, k >= 0.25.

- In PA66-GF30 the chosen rotor passes, but the Campbell margin is just at the limit: torsion1
  (3008 Hz) is 0.100 from 6P, lag1 (1506 Hz) 0.102 from 3P, flap2 (1635 Hz) 0.104 from 4P.
  In PA-CF FDM lag1 sits on 3P at full throttle (margin 0.005).
- **R12 hub thickening.** Real props thicken toward the hub; t/c ramps from tc_hub at the hub to
  the airfoil t/c at `hub_ramp_end`, with a 6 mm root chord floor. Without it the thin root
  sections gave stresses far above yield for any blade. The BEMT keeps the thin-airfoil polar inboard, so
  the drag of the thick root is underestimated (the root carries little thrust).
- **R13 coupled bending.** Flap and lag are coupled through the product of inertia of the
  twisted section; stress is computed as unsymmetric bending.
- **R14 baseline failure is expected.** The identified chord scale gives an aero-equivalent
  blade, thinner and narrower in structure terms than the moulded part; its failure in every
  material says nothing about the real 51466.
- Not modelled: interlayer shear at the printed root fillet (FDM is weakest across layers),
  fatigue, impact, and the hub clamp.

![Campbell diagram](campbell_chosen.png)

The Campbell plot runs past full throttle (to about 31,000 rpm). Between hover (9,780 rpm) and
full throttle, mode lines cross the excitation lines: flap1 crosses 2P, and flap2 and lag1
cross 4P to 6P. A steady flight point near such a crossing would excite that mode. Near
22,000 rpm the flap2 and lag1 curves exchange labels (a step in each): the mode classification
by energy share is near a tie for this twisted blade, so it is a plotting artefact; the set of
frequencies is continuous and every mode enters the margin check.

## 8. Frame fit (R15)

The blade must stay inside a 6.8 mm band measured from the hub base (bell top, z = -3.0 mm) up
to +3.8 mm, and within r <= 65.9 mm. The chosen rotor spans z -3.0 to +3.0 mm, r 65.75 mm: it
fits (mesh and ring checks agree). The identified 51466 reaches z -3.78 mm at the root trailing
edge and does not fit; as with its structure, this is a property of the aero-equivalent
geometry (R14), not of the real part, and it was not adjusted.

## 9. Design space

### Best design per blade count

| B | hover power (W) | shaft (W) | FM | hover rpm | dBA 1 m | dBA 10 m | full thrust (N) | stall / low-Re share | airfoils root / tip | material | w |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 2 | 38.46 | 24.36 | 0.644 | 11,951 | 59.3 | 39.2 | 12.94 | 0.011 / 0.067 | Clark Y / NACA 4412 | PA-CF FDM | 0.833 |
| 3 | 36.17 | 22.83 | 0.687 | 11,175 | 55.5 | 33.6 | 14.19 | 0.008 / 1.0 | SD7037 / SD7037 | PA66-GF30 | 0 |
| 4 | 37.28 | 23.54 | 0.677 | 11,618 | 54.9 | 33.4 | 13.72 | 0.012 / 1.0 | Clark Y / SD8000 | PA66-GF30 | 0.833 |
| **5** | **35.20** | 22.71 | 0.692 | 9,780 | **52.7** | 30.8 | 16.02 | 0.0 / 1.0 | SD8000 / SD8000 | PA66-GF30 | 0 |
| 6 | 35.84 | 23.46 | 0.669 | 9,195 | 53.6 | 32.2 | 16.87 | 0.0 / 1.0 | SD7037 / SD8000 | PA-CF FDM | 0 |

All feasible. The spread in hover power across B is 3.26 W (under 10 %); B matters more for
noise (6.6 dB from B = 2 to B = 5) because more blades share the load at lower rpm and lower
alpha.

![Hover power per blade count](per_blade_count_power.png)

![Hover dBA per blade count](per_blade_count_dba.png)

### Pareto scan

35 designs (5 blade counts times 7 weights), all feasible, re-evaluated at full acoustic
settings. Not every one is non-dominated: the chosen design is both the lowest power and the
quietest. The single outlier at 53.24 W and 66.0 dBA is the B = 2, w = 1 run, stuck in a
stalled optimum.

![Pareto scan](pareto.png)

### Diameter sensitivity (what a larger frame buys)

Separate optimisations at fixed diameter, frame band off, w = 0.5, a smaller budget (30
generations of 30, Nelder-Mead 100). These are not the chosen design and are not constrained
by this frame.

| D (in) | D (mm) | B | hover power (W) | shaft (W) | FM | dBA 1 m | dBA 10 m | full thrust (N) |
|---|---|---|---|---|---|---|---|---|
| 5.1 | 129.5 | 2 | 34.47 | 22.09 | 0.722 | 54.4 | 33.9 | 15.79 |
| 5.2 | 132.1 | 2 | 33.74 | 21.60 | 0.725 | 54.2 | 33.7 | 16.31 |
| 5.3 | 134.6 | 5 | 33.84 | 22.12 | 0.694 | 53.9 | 32.9 | 18.64 |
| 5.4 | 137.2 | 2 | 32.43 | 20.67 | 0.729 | 54.4 | 33.6 | 17.14 |
| 5.5 | 139.7 | 2 | 31.91 | 20.39 | 0.725 | 54.1 | 33.4 | 17.73 |

From 5.1 to 5.5 in the hover power falls by 7.4 % and the noise barely moves. The 5.1 in point
uses less power than the chosen rotor (34.47 W against 35.20 W) at a 1.7 dB higher level: it
was optimised at w = 0.5, at 129.5 mm and without the 6.8 mm band; the run does not separate
the effect of each difference.

## 10. Limits

- BEMT in hover and axial flight only: no forward flight, no rotor-rotor or rotor-frame
  interaction (the arm under the disc adds unsteady loading noise), no motor noise.
- BEMT under-predicts CT by about 20 % on measured props (section 5); i0 and r_int are
  estimates; the baseline geometry is fitted, not measured.
- NeuralFoil accuracy is unchecked below Re 30k, and the E387 check at Re 100k already misses.
- Noise: steady-loading tones are a lower bound; broadband absolute level is extrapolated below
  Re 4e4; the quad is an incoherent sum; no comparison with measured small-rotor spectra.
- Structure: thick-root drag underestimated in BEMT; no fatigue, no interlayer shear, the
  flutter check is a screen; printed parts are less stiff and less fatigue-proof than moulded.
- The baseline is modelled at 131.8 mm (the frame disc), slightly above the 5.1 in nominal.
- Toroidal tips are out of the model.

## CFD cross-check

Source: `docs/generative/prop5/results.json` (mode full, complete run).

Method. The chosen design's hover loads (thrust and torque per unit span at the 50 BEMT stations, times 5 blades, 2.018 N and 0.0222 N m) were spread as a body force on a disk of voxels in ViaForm's own lattice Boltzmann solver (`viaform-fluid`, D3Q19, regularized collision with Smagorinsky LES, Guo forcing per cell). The solver has no rotating geometry, so the rotor is an actuator disk: one cell thick, 24 cells across, regularised by a Gaussian of 1.5 cells. Domain 4D by 4D by 8D (96 by 96 by 192 cells), disk 2D from the upstream face, pressure outlets at both ends, free slip on the sides. The swirl from the torque is included, as a tangential force. Run with `cargo run --release -p viaform-fluid --example actuator_disk docs/generative/prop5/results.json`: stopped at the step cap of 40000 steps without reaching the tolerance: the slipstream velocity still moved by 0.29 % over the last 4000 steps (tolerance 0.2 %), and the numbers are means over that window; the disk-plane ratio drifted by about 0.7 % over the last 20000 steps, so read it as 1.09 plus or minus 0.01, 40000 steps, 668 s wall time on a shared machine.

Scaling. One cell is 5.48 mm and one step 2.81e-5 s. The lattice velocity was chosen so that the momentum theory induced velocity (7.79 m/s) runs at 0.04 lattice units; the highest velocity in the box is 0.085 lattice units (Mach 0.15). The comparison is in ratios, so the scaling only matters for the m/s values. The Reynolds number is not matched: about 576 on the disk diameter in the lattice against about 1.4e5 for the real slipstream.

Numbers. The far wake is read at the vena contracta, the downstream plane where the stream tube that carries the disk's mass flow is narrowest (1.2R downstream here); the velocity is flux weighted inside that tube. Because that plane is picked as the narrowest one, it is not yet the far wake of momentum theory: the pressure there is still slightly below ambient, so even an inviscid jet would read a little under 1 at that plane. The 4R row brackets the result from the other side.

| Check | Momentum theory or BEMT | Actuator disk | Ratio |
|---|---|---|---|
| Slipstream velocity at the vena contracta (1.2R) | far-wake sqrt(2T / (rho A)) = 15.58 m/s | 13.88 m/s | 0.891 |
| Slipstream contraction r_w / R | 1/sqrt(2) = 0.707 | 0.777 | 1.099 |
| Same two, 4R downstream | 15.58 m/s, 0.707 | 12.83 m/s, 0.809 | 0.824, 1.145 |
| Mean axial velocity over the disk | BEMT annulus mean 7.55 m/s | 8.21 m/s | 1.088 |
| Axial momentum balance (flux between two planes plus the change of momentum between them) | applied thrust | | 1.001 |

Limits. This checks the induced flow and the momentum balance of the BEMT loads: that the thrust they add up to drives a slipstream of the speed and contraction momentum theory predicts, and that the BEMT inflow matches what the disk induces. It does not check the blade aerodynamics (section lift and drag, stall), the tip vortices or the noise, which an actuator disk cannot represent. The lattice Reynolds number is far below the real one, so the slipstream spreads and slows by viscosity faster than a real one would; past the vena contracta the velocity falls and the tube widens for that reason (see the 4R row). The Gaussian smoothing blurs the disk edge over about 1.5 of its 24 cells, which widens the tube. The slip-walled box is a short duct: the disk drives a net flow through it of 2 % of the induced velocity, which a rotor in open air would not have, and which adds to the disk-plane velocity.

## 11. Printing and use

- Files: [`prop5.stl`](prop5.stl) (58,138 triangles) and [`prop5.3mf`](prop5.3mf), in mm,
  watertight, one rotor with hub. M5 bore (5.0 mm through), hub 13 mm across and 6 mm thick,
  trailing edge 0.3 mm on every true section (thinner on the fillet blend and down to about
  0.12 mm on the tip cap), rotation counter-clockwise seen from the thrust side. Mirror it for
  the other two motors.
- Material: the rotor passes only in moulded PA66-GF30 (6.20 g). A PA-CF FDM print (5.25 g)
  fails the check (SF 1.49, lag1 on 3P at full throttle): use a print for fit checks and bench
  tests at hover rpm, not for full-throttle flight. Print with layers along the span.
- Balance: the uneven blade spacing is balanced by design (exact centre of mass on the axis),
  but a print is not. Check static balance on a prop balancer before spinning, and stop at any
  vibration near the crossings in section 7.

## 12. Reproduce

```bash
# quick check, about 90 s, writes into docs/generative/prop5/quick/
cargo run --release -p viaform-generative --example prop5 -- quick
# full run, 29.4 min (1762 s) on a loaded 18-core Mac, writes this directory
cargo run --release -p viaform-generative --example prop5 -- full
# unit tests of the module
cargo test --release -p viaform-generative prop
```

Seed 20261128, printed at start; runs are deterministic (the quick run repeated gives
identical numbers). Full run: 327,635 evaluations in the main scan (1605 s), 25,775 in the
diameter sensitivity (154 s). `results.json` is written after every phase; `run.complete` is
true only after the last write.

Polars are generated once and committed (`polars.json`, `airfoils/*.dat`). To regenerate them,
use a Python venv outside the repo with aerosandbox (4.2.8 was used; it brings NeuralFoil; the
version is not pinned in the script):

```bash
python3 -m venv ~/.cache/viaform/prop-venv
~/.cache/viaform/prop-venv/bin/pip install aerosandbox==4.2.8
~/.cache/viaform/prop-venv/bin/python scripts/prop_polars.py
```

## 13. Files

| File | Content |
|---|---|
| `README.md` | this report |
| `results.json` | every number: run, validation, baseline, chosen, per_blade_count, pareto, pareto_loop_settings, diameter_sensitivity, bound, meshes |
| `prop5.stl`, `prop5.3mf` | chosen rotor mesh (generated by the prop5 example, not in git: see section 12) |
| `baseline51466.stl` | identified 51466 mesh (aero-equivalent, for comparison only; generated, not in git) |
| `thrust_vs_rpm.png`, `battery_power_vs_rpm.png`, `dba_vs_rpm.png` | curves, hover to full throttle |
| `hover_spectrum_chosen.png`, `hover_spectrum_baseline.png` | third-octave bands and tones at 1 m, theta 135 deg |
| `blade_chosen.png`, `blade_baseline.png` | planform, sections, twist, chord, side view |
| `campbell_chosen.png` | Campbell diagram, PA66-GF30 |
| `pareto.png`, `per_blade_count_power.png`, `per_blade_count_dba.png` | design space |
| `polars.json`, `airfoils/` | NeuralFoil polars and section coordinates |
| `validation/` | E387 measured polar, UIUC static data for the two props |
| `cfd.json`, `cfd.md` | actuator-disk lattice Boltzmann check (numbers and text) |
