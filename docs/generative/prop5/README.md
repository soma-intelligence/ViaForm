# prop5: a generative quiet propeller for the 5-inch quad

Card VF-46. Spec: [`docs/specs/2026-11-28-prop5-design.md`](../../specs/2026-11-28-prop5-design.md).
Code: `generative/src/prop/` and `generative/examples/prop5.rs`. Every number below comes from
[`results.json`](results.json) of the full run (`run.complete` true, seed 20261128) and, for
the CFD section, [`cfd.json`](cfd.json), except the r_int and i0 sensitivity table in
section 1 (see the note there). Rounding: power to 0.01 W, thrust to 0.01 N, dBA to
0.1 dB, FM to 0.001, ratios to 3 decimals, shares and gains to 0.1 %. Every value is rounded
once from the raw number; differences are computed from the unrounded values.

Case: `drone5` quad of about 823 g (hover thrust 2.018 N per motor), XING2 2306 1755KV, four
motors on one 6S 21700 pack, frame disc 131.8 mm with a 6.8 mm height band over the motor bell.

## 1. Result in one table

The chosen design is a 4-blade rotor, D 131.8 mm (5.19 in), SD8000 sections from root to tip. It is compared with two models of the Gemfan 51466, because the real 51466
geometry is not known (section 3):

- **51466 identified**: chord scale and pitch offset fitted so that the model reproduces the
  measured iFlight bench point exactly (ruling R8). This is an identification, a fit to one
  point, not a validation. It is the reference of the optimiser.
- **51466 estimated**: published dimensions with an estimated chord, not fitted (ruling R19).
  It misses the bench point (thrust +58.1 %) and its chord peaks near c/R 0.19
  (about 12.5 mm, nearly twice a real 51466), but it has a hover FM typical of a stock prop.

| Quantity (one motor, hover 2.018 N unless stated) | prop5 chosen | 51466 identified | 51466 estimated |
|---|---|---|---|
| Blades, diameter | 4, 131.8 mm | 3, 131.8 mm | 3 |
| Hover rpm | 10,917 | 14,233 | 10,012 |
| Hover battery power (W) | **35.83** | 70.57 | 40.42 |
| Hover shaft power (W) | 22.68 | 50.34 | 26.90 |
| Figure of merit FM | 0.691 | 0.311 | 0.583 |
| Hover throttle | 0.332 | 0.450 | 0.311 |
| Hover battery current per motor (A) | 1.71 | 3.47 | 1.93 |
| Hover tip Mach | 0.221 | 0.289 | 0.203 |
| dBA at 1 m, theta 135 deg, one rotor | **53.6** | 67.2 | not computed |
| dBA at 10 m, theta 135 deg, one rotor | **31.5** | 45.4 | not computed |
| Quad (4 rotors) dBA at 1 m / 10 m, theta 135 deg | **59.6 / 37.5** | 73.3 / 51.5 | not computed |
| Full-throttle thrust, four motors on the 6S pack (N) | **9.42** (961 g) | 6.65 (678 g) | not computed on the pack |
| Full-throttle battery power per motor (W), rpm | 267.28, 23,201 | 264.96, 23,387 | |
| Full-throttle pack voltage (V), current per motor (A) | 15.32, 17.4 | 15.41, 17.2 | |
| Full-throttle tip Mach | 0.470 | 0.474 | |
| dBA at 1 m, theta 135 deg, full throttle | 75.3 | 82.6 | |
| Broadband stall share / low-Re share at hover | 0.0 / 1.0 | 1.0 / 1.0 | |
| Material that passes the structure check | **PA66-GF30** (moulded) | none (R14) | |
| Rotor mass from the mesh | **4.76 g** in PA66-GF30 | 1.80 g in PC (aero-equivalent mesh) | |
| Frame fit (band -3.0 to +3.8 mm, r <= 65.9 mm) | ok (z -3.0 to +3.0 mm, r 65.90 mm) | fails (z min -3.78 mm) | |

theta is measured from the rotor axis (thrust up), so 135 deg is 45 deg below the disc plane,
the objective observer. Masses: mesh volume 3502.8 mm^3 (hub included) times the material density
(1360 kg/m^3 PA66-GF30 gives 4.76 g, 1150 kg/m^3 PA-CF gives 4.03 g, 1200 kg/m^3 PC gives
4.20 g), 1498.3 mm^3 times 1200 kg/m^3 for the baseline.

### Power: shaft and battery

Shaft power and FM come from the BEMT. Battery power is the electrical power drawn from the
pack, through a motor and pack model: KV 1755 rpm/V, Rm 76.4 mOhm, ESC efficiency
0.95, 6S modelled at 3.6 V per cell, 21.6 V open circuit (22.2 V is the label nominal at
3.7 V per cell), with sag. Two inputs of that model are estimates, not data: no-load current
i0 = 1.5 A and pack internal resistance r_int = 0.090 ohm for the whole pack. Every
"power" in this README is battery side, per motor, unless it says shaft.

Full throttle is four motors on one 6S pack (ruling R21): all four at the same point, so the
pack carries four times one motor's current and the bus sags by r_int x 4 x I, 0.36 ohm per
motor's amp. The full-throttle point is where motor torque equals prop torque at throttle 1 on
that sagging pack (pack voltage 15.32 V for the chosen rotor, 15.41 V for the identified
baseline). Hover battery power does not depend on this (P = V_m I_m / esc_eff), only the hover
current and voltage do. On the 24 V bench supply of the iFlight table (one motor, no sag) the
identified baseline gives the measured 16.19 N by construction; on the shared pack it gives
6.65 N, and the optimiser's full-thrust floor is that value on the same supply.

Sensitivity of full throttle to the two estimates (chosen rotor and identified baseline, same
geometry, re-evaluated with the library outside the optimiser; the Campbell margin is taken at
each full-throttle rpm, pass needs 0.10). Provenance: only the row at the modelled values is in
`results.json`; the other rows came from a one-off evaluation with a temporary example that was
not committed, so they are not reproducible from this repository as is. Rerun them by calling
`motor::full_throttle` and `structure::check_result` on the chosen rotor with a modified `Pack`
and `Motor`.

| r_int (ohm), i0 (A) | chosen rpm | chosen thrust (N) | baseline thrust (N) | ratio | Campbell PA66-GF30 | PA-CF FDM | PC | materials that pass |
|---|---|---|---|---|---|---|---|---|
| 0.090, 1.5 (used) | 23,201 | 9.42 | 6.65 | 1.418 | 0.100 | 0.011 | 0.048 | PA66-GF30 |
| 0.060, 1.5 | 25,191 | 11.14 | 8.11 | 1.373 | 0.025 | 0.044 | 0.079 | none |
| 0.120, 1.5 | 21,632 | 8.17 | 5.56 | 1.470 | 0.059 | 0.057 | 0.019 | none |
| 0.090, 1.0 | 23,385 | 9.57 | 6.78 | 1.413 | 0.094 | 0.019 | 0.056 | none |
| 0.090, 2.0 | 23,017 | 9.27 | 6.51 | 1.424 | 0.096 | 0.003 | 0.040 | none |
| 0.0225, 1.5 (old single-motor sag) | 28,695 | 14.50 | 10.75 | 1.349 | 0.056 | 0.013 | 0.007 | none |

Full-throttle thrust moves by about 18 % for a third less r_int and 13 % for a third more; i0 moves it
by under 2 %. The ratio to the baseline stays between 1.35 and 1.48. **The Campbell pass is not
robust**: the chosen rotor passes in PA66-GF30 at the used estimates only; with r_int 0.060 ohm, r_int 0.120 ohm, i0 1.0 A, i0 2.0 A or the old single-motor sag the full-throttle rpm moves a mode onto an excitation line and no material passes. The chosen full-throttle rpm sits just outside a
crossing for the estimated pack; a measured r_int and i0 are needed before the structure
result means anything (section 7). The last row, r_int / 4, is the sag of the previous
single-motor model.

### The honest gain

The identified baseline reproduces the measured full-throttle point, but to do so its chord
scale s = 0.581 and pitch offset +2.41 deg lump the unknown geometry and the model bias
together. At hover that rotor is stalled: FM 0.311, broadband stall share 1.0. Spec section 2
expects FM 0.5 to 0.6 for a stock 5-inch prop. Gains quoted against the identified baseline are
therefore inflated. The estimated baseline has a plausible hover FM (0.583) but misses the bench
point by +58.1 % in thrust and has a chord nearly twice a real 51466's, so it is not the
real prop either.

| Hover gain of prop5 | against identified 51466 | against estimated 51466 |
|---|---|---|
| Battery power | -49.2 % | -11.4 % |
| Shaft power | -54.9 % | -15.7 % |
| dBA at 1 m, theta 135 deg | -13.6 dB | not computed |

The hover power saving against a real 51466 is likely near the low end of that range, and
depends on the real prop's FM. A real 51466 at FM 0.60 would need P_ideal / FM =
26.13 W of shaft power at its 131.8 mm disc (P_ideal 15.68 W), so the chosen rotor's
22.68 W would save about 13.2 % of shaft power; at FM 0.65 about 6.0 %; at FM 0.55
about 20.4 %. The 12.5 mm chord of the estimated rotor makes its FM an estimate too, not a
measurement. A thrust-stand hover point of a real 51466 on this motor would settle it. The
noise reduction of 13.6 dB is also measured against the stalled baseline; part of it is the stall
itself (section 6), which a real 51466 may show less of at hover. The noise of the estimated
baseline was not computed in this run.

Full-throttle thrust is 41.8 % above the identified baseline on the same shared pack
(9.42 N against 6.65 N), at 267.28 W against 264.96 W per motor. The chosen rotor loads the
motor harder and turns slower (23,201 rpm against 23,387 rpm), at a lower tip Mach.

## 2. "Thrust multiplied": what physics allows

Momentum theory gives the least power any rotor of disc A needs to hover at thrust T:
P_ideal = T^1.5 / sqrt(2 rho A). FM = P_ideal / P_shaft.

| | prop5 chosen | 51466 identified |
|---|---|---|
| Disc diameter (m), area (m^2) | 0.1318, 0.01364 | 0.1318, 0.01364 |
| P_ideal at 2.018 N (W) | 15.68 | 15.68 |
| Hover shaft power (W), FM | 22.68, 0.691 | 50.34, 0.311 |
| Ceiling at FM = 1: hover power gain still possible (1 - FM) | 30.9 % | 68.9 % |
| Ceiling at FM = 1: thrust ratio at equal shaft power ((1/FM)^(2/3)) | 1.279 | 2.176 |

- The real limit is the FM = 1 ceiling at the design's own disc. For the chosen rotor it is a
  thrust ratio of 1.279 at equal shaft power, or 30.9 % less hover power. No design inside this
  disc can do better than an ideal actuator disc; a real rotor with profile drag and tip loss
  can recover only part of the remaining 30.9 %.
- Measured at the identified baseline's hover power, the chosen rotor gives 1.742 times the
  hover thrust (at 14,312 rpm, battery power equal) and 1.743 times (at 14,315 rpm, shaft power
  equal). That large ratio exists only because the identified baseline is so inefficient
  (FM 0.311): against it the FM = 1 ceiling is 2.176.
- The FM-based figures (FM2/FM1)^(2/3) = 1.701 (equal discs) and 1.701 (with the area ratio
  1.000) are estimates, not bounds: FM changes with thrust, and the measured 1.742 exceeds them.
  Against the estimated baseline (FM 0.583) the same estimate is (0.691/0.583)^(2/3) = 1.120,
  computed here from the two FMs in `results.json`.
- Thrust cannot be multiplied at equal power beyond the ceiling. Against a stock prop at FM
  0.5 to 0.6 the estimate (0.691/FM_stock)^(2/3) gives about 1.10 to 1.24 times the thrust at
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
3. **Motor and pack** (`motor.rs`): as above, with the pack shared by the four motors (R21);
   single-motor bench references (the iFlight point, the identification, the validation
   and the structure unit test) use a fixed bench supply, one motor, no sag. Infeasible hover (throttle
   above 1) is an error, not a clipped value (R9).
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
   13 mm hub, 6 mm thick, trailing edge opened to 0.3 mm. The root loop is lofted about its
   centroid, or about the nearest point it is star-shaped about when the centroid fails (the
   first full run after R21 picked a rotor whose thick SD7037 root grazed its centroid along
   the lower trailing edge and could not be meshed; this run uses the fixed loft).
7. **Optimiser** (`optimize.rs`): differential evolution with integer and categorical
   variables (19 variables), one seeded run per blade count B = 2 to 6 and per weight
   w = k/6, k = 0 to 6 (35 runs, 150 generations of 60), then Nelder-Mead (300 evaluations).
   Objective (R16): J = w P/P_ref + (1 - w) 10^((dBA - dBA_ref)/20), refs = identified 51466
   hover. Constraints: hover feasible, full-throttle thrust on the shared pack at least the
   identified 51466's 6.65 N on the same pack, structure pass in one material, tip Mach under
   0.6, no hub overlap, balance, no extrapolated outboard station, loft guards and the frame
   band (R15). Every run's best design is re-evaluated at full acoustic settings. Pick: lowest
   hover dBA among feasible designs within 2 % of the lowest hover power.

The chosen design came from the B = 4, w = 0.833 run. Its hover power is 0.7 % above the lowest of the 35 designs (35.57 W, B = 6, w = 0.833), inside the 2 % window, and it is 1.2 dB quieter than that design; it is not the quietest: the quietest feasible design (50.7 dBA, B = 5, w = 0)
uses 45.36 W, outside the 2 % power window of the pick rule.

Chosen geometry (from `results.json` `chosen.geometry`): blades at 0.0, 89.5, 180.0 and
269.5 deg; twist Bezier control values 21.0, 5.2, 26.0, 9.9 deg from hub to tip; chord
peak 14.9 mm near r 24 mm, 7.6 mm at the tip, root chord 9.12 mm; t/c 0.115 root, 0.060
tip; hub thickening tc_hub 0.445 ramping out to r/R 0.301; tip sweep 5.0 deg (quarter-chord
offset 0.43 mm at the tip) and rake +1.00 mm, both from r/R 0.85.

![Chosen blade](blade_chosen.png)

![Baseline blade](blade_baseline.png)

The identified baseline peaks at about 7.4 mm chord (from its Bezier law in `results.json`),
close to a real 51466, but s and the pitch offset absorb model bias: this is an
aero-equivalent geometry, and no claim is made that the true chord is narrower.

## 4. Curves against rpm

Each curve runs from the rotor's hover rpm to its full-throttle rpm on the shared pack.

![Thrust against rpm](thrust_vs_rpm.png)

![Battery power against rpm](battery_power_vs_rpm.png)

![dBA against rpm](dba_vs_rpm.png)

The legend box can cover the last part of the upper curve in these plots; the end values are
in the table of section 1.

## 5. Validation

| Check | Result | Target | Met |
|---|---|---|---|
| E387 polar, Re 100k, linear range -3 to 8 deg (UIUC LSAT vol. 5, 10 points) | cl max error 0.111 (mean 0.058); cd mean error 26.0 % (max 41.9 %) | cl 0.1, cd 20 % | no |
| E387 polar, Re 200k | cl max error 0.065 (mean 0.039); cd mean error 11.8 % (max 20.8 %) | cl 0.1, cd 20 % | yes |
| UIUC static, APC Free Flight 4.2 x 4 (measured geometry) | CT mean -20.1 % (max 21.5 %); CP mean -23.6 % (max 36.7 %) | CT 10 %, CP 15 % | no |
| UIUC static, GWS Direct Drive 5 x 4.3 | CT mean -19.1 % (max 28.7 %); CP mean absolute error 8.3 %, max 15.9 % (signed mean +0.9 %) | CT 10 %, CP 15 % | CT no; CP mean yes, max no |
| 51466 estimated vs iFlight 24 V point (36.21 A, 869 W, 1651 g) | thrust +58.1 %, power +47.0 % | 10 %, 15 % | no |
| 51466 identified (R8) | residuals -4e-09 thrust, -6e-09 power at 35,159 rpm | identification (fit), not a validation | not applicable |
| Gutin vs FW-H loading term (compact station, B 2, tip Mach 0.3) | worst 0.0002 dB over harmonics | agree | yes |
| BPM vs NASA RP-1218 appendix D tables D2 and D3 (NACA 0012) | D2 0.006 dB, D3 0.19 dB | match | yes |
| Beam vs closed-form uniform cantilever (PC, 8 x 1.5 x 90 mm) | flap1 5e-08, flap2 2e-06, torsion1 2.6e-04 relative | match | yes |

- **Spec criterion 1 is not met.** It asks the BEMT to reproduce the 51466 bench point within
  10 % thrust and 15 % power. The model with the estimated geometry misses it (+58.1 %,
  +47.0 %). The identified baseline matches the point only because its chord scale and
  pitch offset were fitted to it: that is an identification, and it validates nothing. The
  polar part of criterion 1 is met at Re 200k and missed at Re 100k.
- **Polar (Re 100k).** NeuralFoil misses at Re 100k, the side of the grid nearest the hover
  Reynolds numbers, and the Re interpolation between grid values adds to it. Hover stations
  here run below Re 4e4, where NeuralFoil itself has no wind-tunnel check.
- **BEMT (R7).** On two small props with measured geometry, CT is about 20 % low on both. CP
  is 23.6 % low on average on the APC; on the GWS the signed mean is +0.9 % but the mean absolute
  error is 8.3 % and the worst point 15.9 %, over the 15 % target. Because both designs and the
  identified baseline run through the same model, the bias partly cancels in comparisons, but
  absolute thrust and power carry this uncertainty.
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
| 90 (disc plane) | 49.1 | 27.3 | 55.2 / 33.3 | 63.5 | 42.8 | 69.6 / 48.8 |
| 135 (objective) | 53.6 | 31.5 | 59.6 / 37.5 | 67.2 | 45.4 | 73.3 / 51.5 |
| 180 (on axis, below) | 54.9 | 32.8 | 60.9 / 38.8 | 68.7 | 46.9 | 74.7 / 52.9 |

Split at 1 m, theta 135 deg: chosen tonal 31.6 dBA, broadband 53.6 dBA; baseline tonal 55.6
dBA, broadband 66.9 dBA. The worst angle of the three is on axis (180 deg) for both. On axis
the steady-loading tone vanishes (tonal about -85.7 dBA), as theory says.

![Hover spectrum, chosen](hover_spectrum_chosen.png)

![Hover spectrum, baseline](hover_spectrum_baseline.png)

- The baseline's loudest tone is its blade-passing frequency (711.6 Hz, 56.5 dB). The chosen
  rotor's loudest tone is its blade-passing tone (728 Hz, 32.4 dB); its blades sit at 0.0, 89.5, 180.0, 269.5 deg,
  close to even, so little tonal energy moves to shaft harmonics. Both spectra are broadband-dominated
  above 2 kHz.
- **The main physical reason for the drop is stall.** The share of broadband energy from
  stalled segments goes from 1.0 (baseline) to 0.0 (chosen). A blade that hovers at moderate
  alpha avoids separation noise, and the lower hover rpm (10,917 against 14,233) lowers every
  source.
- **Tonal level is a lower bound.** Only steady loading and thickness are modelled: no unsteady
  loading from the arm under the disc, no inflow turbulence or ingestion, no installation
  effects, no motor noise. Real hover tones, above all the higher harmonics, are louder.
- **Broadband absolute level is extrapolated for every 5-inch prop** (R10, R11). BPM is fitted
  above Re 4e4 and every hover segment of the chosen rotor and of the baseline is below it
  (low-Re share 1.0 for both; across the 35 designs it ranges from 0.063 to 1.0). The stall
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

Full-throttle loads on the shared pack, chosen rotor (23,201 rpm) and identified baseline
(23,387 rpm):

| Material | chosen max stress (MPa) | SF | tip defl. / R | Campbell margin | flutter k | pass | baseline max stress (MPa) | SF | tip defl. / R | Campbell margin | flutter k | pass |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| PA66-GF30 (moulded) | 32.6 | 3.37 | 2.19 % | 0.100 | 0.709 | **yes** | 195.8 | 0.56 | 3.59 % | 0.006 | 0.369 | no |
| PA-CF FDM (printed) | 31.5 | 2.38 | 2.75 % | 0.011 | 0.631 | no | 198.4 | 0.38 | 4.37 % | 0.025 | 0.329 | no |
| PC (moulded) | 31.8 | 1.89 | 3.10 % | 0.048 | 0.387 | no | 197.8 | 0.30 | 4.64 % | 0.008 | 0.202 | no |

Pass needs SF >= 2, deflection < 5 %, margin >= 0.10, k >= 0.25.

- **Changed by R21.** With the shared pack the chosen rotor's full-throttle rpm is 23,201
  (the design chosen before R21 ran at 27,064 rpm on the single-motor sag), so stresses are moderate (SF 1.89 to 3.37) and the binding check is
  the Campbell margin. The chosen rotor passes only in **PA66-GF30**, with the margin just above
  the limit: flap2 (1406 Hz) 0.100 from 4P, lag1 (2580 Hz) 0.101 from 6P, torsion1 (2705 Hz) 0.142 from 6P, flap1 (628 Hz) 0.231 from 2P. PA-CF FDM fails on Campbell margin 0.011; PC fails on SF 1.89 and Campbell margin 0.048.
- **The pass is fragile** (section 1, sensitivity table): it holds only near the estimated
  r_int 0.090 ohm and i0 1.5 A. Since the Campbell check is evaluated at the
  full-throttle rpm only, a few hundred rpm of model error moves a mode line onto an
  excitation line. Treat the structure result as unconfirmed until r_int and i0 are measured
  and the first modes are measured on a printed blade (tap test).
- **R12 hub thickening.** Real props thicken toward the hub; t/c ramps from tc_hub at the hub to
  the airfoil t/c at `hub_ramp_end`, with a 6 mm root chord floor. Without it the thin root
  sections gave stresses far above yield for any blade. The BEMT keeps the thin-airfoil polar
  inboard, so the drag of the thick root is underestimated (the root carries little thrust).
- **R13 coupled bending.** Flap and lag are coupled through the product of inertia of the
  twisted section; stress is computed as unsymmetric bending.
- **R14 baseline failure is expected.** The identified chord scale gives an aero-equivalent
  blade, thinner and narrower in structure terms than the moulded part; its failure in every
  material says nothing about the real 51466.
- Not modelled: the sweep and rake offsets of the sections (the beam stacks every section on
  the pitch axis, so the chosen rotor's 5.0 deg tip sweep, 0.43 mm quarter-chord offset at the
  tip, and 1.00 mm rake add bending-torsion coupling and centrifugal moments the check does not
  see), interlayer shear at the printed root fillet (FDM is weakest across layers), fatigue,
  impact, and the hub clamp.

![Campbell diagram](campbell_chosen.png)

The Campbell plot (in PA66-GF30) runs past full throttle. Between hover (10,917 rpm) and full throttle
(23,201 rpm) mode lines cross excitation lines; a steady flight point near such a crossing would
excite that mode. Where two mode curves exchange labels (a step in each), the mode
classification by energy share is near a tie for this twisted blade: it is a plotting artefact,
the set of frequencies is continuous and every mode enters the margin check.

## 8. Frame fit (R15)

The blade must stay inside a 6.8 mm band measured from the hub base (bell top, z = -3.0 mm) up
to +3.8 mm, and within r <= 65.9 mm. The chosen rotor spans z -3.0 to +3.0 mm, r 65.90 mm: it
fits (ring check; the mesh gives z -3.0 to +3.0 mm, r 65.90 mm). The identified 51466
reaches z -3.78 mm at the root trailing edge and does not fit; as with its structure, this is a
property of the aero-equivalent geometry (R14), not of the real part, and it was not adjusted.
The baseline's `results.json` violations are frame_fit 0.783, extrapolated 0.233 (the share
of outboard hover stations with a low-confidence polar lookup) and structure 1.556.

## 9. Design space

### Best design per blade count

| B | hover power (W) | shaft (W) | FM | hover rpm | dBA 1 m | dBA 10 m | full thrust (N) | stall / low-Re share | airfoils root / tip | material | w |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 2 | 37.71 | 23.80 | 0.659 | 11,793 | 58.4 | 38.2 | 8.71 | 0.004 / 0.067 | SD7037 / SD7037 | PC | 0.5 |
| 3 | 36.96 | 23.49 | 0.668 | 11,204 | 51.7 | 30.7 | 9.16 | 0.013 / 0.114 | E387 / E387 | PC | 0.5 |
| **4** | **35.83** | 22.68 | 0.691 | 10,917 | **53.6** | 31.5 | 9.42 | 0.0 / 1.0 | SD8000 / SD8000 | PA66-GF30 | 0.833 |
| 5 | 36.10 | 23.47 | 0.670 | 9,711 | 53.9 | 32.6 | 9.85 | 0.031 / 0.566 | NACA 4412 / SD8000 | PA-CF FDM | 0.5 |
| 6 | 35.57 | 23.06 | 0.680 | 9,665 | 54.9 | 33.0 | 9.89 | 0.0 / 1.0 | SD8000 / SD8000 | PA66-GF30 | 0.833 |

All feasible. The spread in hover power across B is 2.14 W (6.0 % of the lowest); the spread in
dBA at 1 m is 6.7 dB, B = 2 the loudest. Each row is picked within its B by the same rule as
the chosen design (lowest dBA within 2 % of the lowest power), so it is not the quietest design
of that B.

![Hover power per blade count](per_blade_count_power.png)

![Hover dBA per blade count](per_blade_count_dba.png)

### Pareto scan

35 designs (5 blade counts times 7 weights), 35 feasible, re-evaluated at full acoustic settings.
Hover power runs from 35.57 W (B = 6, w = 0.833) to 45.36 W (B = 5, w = 0), dBA at 1 m from
50.7 (B = 5, w = 0, 45.36 W) to 62.2. The trade is real in this run: the quietest designs cost about
26.6 % more hover power than the chosen one.

![Pareto scan](pareto.png)

### Diameter sensitivity (what a larger frame buys)

Separate optimisations at fixed diameter, frame band off, w = 0.5, a smaller budget (30
generations of 30, Nelder-Mead 100). These are not the chosen design and are not constrained
by this frame.

| D (in) | D (mm) | B | hover power (W) | shaft (W) | FM | dBA 1 m | dBA 10 m | full thrust (N) |
|---|---|---|---|---|---|---|---|---|
| 5.1 | 129.5 | 4 | 34.56 | 22.83 | 0.699 | 51.9 | 31.1 | 10.00 |
| 5.2 | 132.1 | 5 | 33.75 | 22.22 | 0.704 | 50.4 | 29.1 | 10.20 |
| 5.3 | 134.6 | 4 | 32.41 | 21.01 | 0.731 | 50.3 | 28.8 | 10.51 |
| 5.4 | 137.2 | 4 | 32.56 | 21.35 | 0.706 | 50.4 | 29.1 | 10.30 |
| 5.5 | 139.7 | 3 | 32.26 | 20.91 | 0.707 | 49.1 | 27.6 | 10.46 |

From 5.1 to 5.5 in the hover power falls by 6.7 %; dBA at 1 m stays between
49.1 and 51.9 across the five runs, which landed on different blade counts. Every point uses less power than the chosen rotor
(34.56 W at 5.1 in against 35.83 W): they were optimised at w = 0.5 without the 6.8 mm band, and
the run does not separate the effect of each difference.

## 10. Limits

- BEMT in hover and axial flight only: no forward flight, no rotor-rotor or rotor-frame
  interaction (the arm under the disc adds unsteady loading noise), no motor noise.
- BEMT under-predicts CT by about 20 % on measured props (section 5); i0 and r_int are
  estimates, and full throttle and the Campbell pass depend on them (section 1); the baseline
  geometry is fitted, not measured.
- Full throttle assumes all four motors at the same point on one pack; a manoeuvre with
  unequal motors sags the pack differently.
- NeuralFoil accuracy is unchecked below Re 30k, and the E387 check at Re 100k already misses.
- Noise: steady-loading tones are a lower bound; broadband absolute level is extrapolated below
  Re 4e4; the quad is an incoherent sum; no comparison with measured small-rotor spectra.
- Structure: sweep and rake offsets of the sections are ignored; thick-root drag
  underestimated in BEMT; no fatigue, no interlayer shear, the flutter check is a screen;
  printed parts are less stiff and less fatigue-proof than moulded.
- The baseline is modelled at 131.8 mm (the frame disc), slightly above the 5.1 in nominal.
- Toroidal tips are out of the model.

## CFD cross-check

Source: `docs/generative/prop5/results.json` (mode full, complete run).

Method. The chosen design's hover loads (thrust and torque per unit span at the 50 BEMT stations, times 4 blades, 2.018 N and 0.0198 N m) were spread as a body force on a disk of voxels in ViaForm's own lattice Boltzmann solver (`viaform-fluid`, D3Q19, regularized collision with Smagorinsky LES, Guo forcing per cell). The solver has no rotating geometry, so the rotor is an actuator disk: one cell thick, 24 cells across, regularised by a Gaussian of 1.5 cells. Domain 4D by 4D by 8D (96 by 96 by 192 cells), disk 2D from the upstream face, pressure outlets at both ends, free slip on the sides. The swirl from the torque is included, as a tangential force. Run with `cargo run --release -p viaform-fluid --example actuator_disk docs/generative/prop5/results.json`: stopped at the step cap of 40000 steps without reaching the tolerance: the slipstream velocity still moved by 0.23 % over the last 4000 steps (tolerance 0.2 %), and the numbers are means over that window; the disk-plane ratio moved by 0.3 % over the last 19750 steps, so read it as 1.07 plus or minus 0.01, 40000 steps, 637 s wall time on a shared machine.

Scaling. One cell is 5.49 mm and one step 2.83e-5 s. The lattice velocity was chosen so that the momentum theory induced velocity (7.77 m/s) runs at 0.04 lattice units; the highest velocity in the box is 0.087 lattice units (Mach 0.15). The comparison is in ratios, so the scaling only matters for the m/s values. The Reynolds number is not matched: about 576 on the disk diameter in the lattice against about 1.4e5 for the real slipstream.

Numbers. The far wake is read at the vena contracta, the downstream plane where the stream tube that carries the disk's mass flow is narrowest (1.25R downstream here); the velocity is flux weighted inside that tube. Because that plane is picked as the narrowest one, it is not yet the far wake of momentum theory: the pressure there is still slightly below ambient, so even an inviscid jet would read a little under 1 at that plane. The 4R row brackets the result from the other side.

| Check | Momentum theory or BEMT | Actuator disk | Ratio |
|---|---|---|---|
| Slipstream velocity at the vena contracta (1.25R) | far-wake sqrt(2T / (rho A)) = 15.54 m/s | 14.06 m/s | 0.905 |
| Slipstream contraction r_w / R | 1/sqrt(2) = 0.707 | 0.767 | 1.085 |
| Same two, 4R downstream | 15.54 m/s, 0.707 | 13.03 m/s, 0.796 | 0.838, 1.126 |
| Mean axial velocity over the disk | BEMT annulus mean 7.53 m/s | 8.09 m/s | 1.074 |
| Axial momentum balance (flux between two planes plus the change of momentum between them) | applied thrust | | 1.000 |

Limits. This checks the induced flow and the momentum balance of the BEMT loads: that the thrust they add up to drives a slipstream of the speed and contraction momentum theory predicts, and that the BEMT inflow matches what the disk induces. It does not check the blade aerodynamics (section lift and drag, stall), the tip vortices or the noise, which an actuator disk cannot represent. The lattice Reynolds number is far below the real one, so the slipstream spreads and slows by viscosity faster than a real one would; past the vena contracta the velocity falls and the tube widens for that reason (see the 4R row). The Gaussian smoothing blurs the disk edge over about 1.5 of its 24 cells, which widens the tube. The slip-walled box is a short duct: the disk drives a net flow through it of 3 % of the induced velocity, which a rotor in open air would not have, and which adds to the disk-plane velocity.

## 11. Printing and use

- Files: [`prop5.stl`](prop5.stl) (46,584 triangles) and [`prop5.3mf`](prop5.3mf), in mm,
  watertight, one rotor with hub. M5 bore (5.0 mm through), hub 13 mm across and 6 mm thick,
  trailing edge 0.3 mm on every true section (thinner on the fillet blend and on the tip cap),
  rotation counter-clockwise seen from the thrust side. Mirror it for the other two motors.
- Material: the rotor passes the check only in PA66-GF30 (4.76 g), and only at
  the estimated r_int and i0 (section 7). Until the pack and motor are measured and a printed
  blade's first modes are tap-tested, use a print for fit checks and bench tests at hover rpm,
  not for full-throttle flight. Print with layers along the span.
- Balance: the uneven blade spacing is balanced by design (exact centre of mass on the axis),
  but a print is not. Check static balance on a prop balancer before spinning, and stop at any
  vibration near the crossings in section 7.

## 12. Reproduce

```bash
# quick check, about 90 s, writes into docs/generative/prop5/quick/ (not in git)
cargo run --release -p viaform-generative --example prop5 -- quick
# full run, 37.5 min (2250 s) on a loaded 18-core Mac, writes this directory
cargo run --release -p viaform-generative --example prop5 -- full
# CFD cross-check of the chosen design, 11 to 30 min depending on the load of the machine
cargo run --release -p viaform-fluid --example actuator_disk docs/generative/prop5/results.json
# unit tests of the module
cargo test --release -p viaform-generative --lib prop::
```

Seed 20261128, printed at start; runs are deterministic (the quick run repeated gives
identical numbers). Full run: 327,635 evaluations in the main scan (2077 s), 25,775 in the
diameter sensitivity (169 s). `results.json` is written after every phase; `run.complete` is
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
| `results.json` | every number: run (with supply and motor), validation, baseline, chosen, per_blade_count, pareto, pareto_loop_settings, diameter_sensitivity, bound, meshes |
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
