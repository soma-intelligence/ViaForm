# Generative propeller for the 5-inch quad (prop5)

Date: 2026-11-28. Status: draft for owner review. Card: VF-46.

## 1. Goal

Design, with ViaForm's generative engine, a propeller for the `drone5` quad (5.1 in class, 2207 to
2306 motor, 6S) that is quieter and more efficient than the stock Gemfan 51466, and back every
claim with an analysis of thrust, flow and noise that a reviewer can check.

Deliverables:

1. Rust module `generative/src/prop/` and example `generative/examples/prop5.rs`.
2. `docs/generative/prop5/`: STL and 3MF of the chosen prop, PNG plots (thrust, power and dBA
   against RPM, noise spectrum at hover, blade geometry, Pareto front), `results.json`, and a
   README with method, numbers, validation and limits.

Success criteria:

- The BEMT model reproduces the 51466 reference point on the XING2 2306 1755KV within 10 % on
  thrust and 15 % on electrical power (iFlight table: 24 V, 100 % throttle, 1651 g, 36.21 A,
  869 W), and the published low-Re polar used for validation within the tolerances in section 6.
- The README states the real gain against the 51466 in hover power (W at 205.8 g per motor),
  full-throttle thrust and dBA at 1 m and 10 m, with the momentum-theory bound next to it.
- The chosen prop passes the structural check (section 4.5) in at least one printable or
  moldable material.

## 2. Physics bound, stated up front

Hover thrust per motor: 823 g / 4 = 205.8 g = 2.018 N. Disc of 5.1 in (D = 0.1295 m),
A = 0.01318 m^2, rho = 1.225 kg/m^3.

Ideal (Froude) induced power: P_ideal = T^1.5 / sqrt(2 rho A) = 16.0 W.

A stock 5-inch prop has a figure of merit FM = P_ideal / P_shaft of about 0.5 to 0.6 (27 to 32 W
shaft at hover). A very good small rotor reaches about 0.70 to 0.75. At equal diameter the
hover power saving is then bounded near 25 to 35 %, and the thrust gain at equal power near 15 to
22 % (T grows with P^(2/3)). Only disc area moves the bound itself, and the frame clearance caps
the diameter. "Thrust multiplied" is not physically available against the 51466; the README
reports the real figure and this bound side by side. A large gain is only possible against a bad
baseline, and the README says so.

## 3. Approach (approved 2026-11-28)

All analysis and optimisation in Rust. Airfoil polars computed once by NeuralFoil (a network
trained on XFOIL runs, pure numpy) through a Python script, stored as JSON in the repo, and read
by Rust. XFOIL itself is not installed on this machine. Rejected: a Rust XFOIL clone (weeks of
risk for little accuracy over NeuralFoil) and an all-Python pipeline (the work belongs in
`generative/`).

## 4. Components

Each file has one job and is tested on its own.

### 4.1 `prop/polar.rs` and `scripts/prop_polars.py`

- Airfoil set: E387, SD7037, S1223, Clark Y, SD8000, a thin cambered plate-like section
  (GOE 417a or similar), and NACA 4412 as a reference. Coordinates stored in
  `docs/generative/prop5/airfoils/*.dat`.
- Grid: Re from 10k to 300k (log spaced, about 12 values), alpha from -10 to +20 deg in 0.5 deg
  steps, Ncrit 7 (free-flight turbulence for small rotors). Outputs: cl, cd, cm, top and bottom
  boundary-layer displacement thickness at the trailing edge (needed by BPM), transition point.
- Beyond the NeuralFoil range (|alpha| > about 20 deg, needed near the hub and at start-up), the
  polar is blended into a flat-plate post-stall model (Viterna and Corrigan 1981).
- Rust side: bilinear lookup in (log Re, alpha), plus a per-section thickness scaling for t/c
  changes within plus or minus 2 % of the base airfoil.
- The script runs once. If NeuralFoil cannot be installed (network), the fallback is the UIUC
  measured polars that are tabulated in the literature for E387 and SD7037, entered by hand, and
  the README says which source each polar comes from.

### 4.2 `prop/bemt.rs`

- Blade element momentum theory in hover and axial climb, 40 to 60 radial stations with cosine
  spacing toward the tip.
- Per station: solve for the inflow angle phi with the robust single-equation method of Ning
  (2014), which always converges, instead of iterating on a and a'.
- Prandtl tip and hub loss factor F. Glauert-Buhl correction for high induction.
- 3D rotational augmentation of the inboard lift (Snel et al. 1994), on by default, switchable.
- Outputs: thrust, torque, shaft power, CT, CP, FM, and per-station loads (dT/dr, dQ/dr, local
  velocity, Re, alpha, cl, cd), which acoustics and structure use.
- Tip shapes: sweep and rake change the geometry (quarter-chord line) and enter the BEMT only
  through the local effective chord and radius. A toroidal or loop tip cannot be modelled by
  BEMT. It is described qualitatively in the README with the published claims and their limits,
  and it is not part of the optimisation.

### 4.3 `prop/motor.rs`

- Simple DC motor model: KV 1755 rpm/V, Rm 76.4 mOhm, no-load current I0 (from the iFlight table,
  or about 1.5 A at 10 V if the table does not give it), ESC efficiency 0.95, 6S pack with a sag
  model (22.2 V nominal, internal resistance of the 6S 21700 pack from `drone5.json`).
- At full throttle the RPM is where motor torque equals the prop torque. At hover the RPM is
  where thrust equals 2.018 N. The electrical power at each point is reported, so the iFlight
  reference point can be compared on electrical watts.

### 4.4 `prop/acoustics.rs`

- Tonal noise: the Ffowcs Williams-Hawkings equation in the time domain, Farassat formulation
  1A (Farassat 2007, Brentner and Farassat 2003), for a rotor in hover: loading (thrust and
  torque per station, compact dipole at the quarter chord, swept and raked) and thickness
  (chordwise panels on the mean surface, non-compact in chord), retarded time solved per source.
  Harmonics m = 1 to 20 of the shaft frequency are summed with each blade's azimuth phase, so
  uneven blade spacing comes out without a special case (equal spacing leaves only multiples of
  the blade-passing frequency). This replaces Hanson's frequency-domain form (Hanson 1980): same
  FW-H physics, and it takes uneven spacing, sweep and rake with no special case. The compact
  Gutin result is kept as a check of the loading term.
- Broadband: Brooks, Pope and Marcolini (1989), with turbulent boundary layer trailing-edge noise
  (pressure side, suction side, separation), tip vortex formation and trailing-edge bluntness.
  The boundary-layer thickness comes from the polar data (section 4.1), or from the BPM empirical
  fit for a tripped boundary layer when it is missing. Laminar boundary layer vortex shedding is
  computed and reported, but flagged as uncertain at these Reynolds numbers.
- Observers: 1 m and 10 m, at several angles from the rotor axis (0 to 180 deg). The reported
  dBA is at 45 deg below the disc, and the worst angle is also given. A-weighting per IEC 61672.
  The 10 m figure uses spherical spreading plus ISO 9613-1 atmospheric absorption.
- For the full quad: 4 incoherent rotors (+6 dB at the same distance), stated as a simplification.

### 4.5 `prop/structure.rs`

- Blade as a cantilever from the hub, sections from the airfoil shape scaled by chord and t/c.
- Stresses per station: centrifugal (integral of rho omega^2 r A from r to the tip, divided by
  A), flap and lag bending from the BEMT loads, combined at the extreme fibre. Section properties
  (area, second moments, torsion constant) from the actual airfoil polygon.
- First flap, lag and torsion frequencies by a Rayleigh-Ritz or finite-element beam with
  centrifugal stiffening, drawn as a Campbell diagram against the 1P to 6P lines over the RPM
  range. Margin from each crossing at full throttle.
- Flutter: classical bending-torsion flutter margin by the reduced-frequency criterion for
  propellers (torsion frequency against the relative speed at 75 % radius), and a check that the
  section's elastic axis and centre of mass sit near the quarter chord. Stated as an engineering
  screen, not a flutter analysis.
- Materials: moulded polycarbonate (what Gemfan uses), PA66-GF30 moulded, PA-CF printed (FDM,
  weaker across layers, laid with layers along the span). Pass: safety factor 2 on yield at
  full throttle, tip deflection under 5 % of radius, no Campbell crossing within 10 % of the
  full-throttle RPM. Fatigue is mentioned as a limit, not computed.

### 4.6 `prop/geometry.rs`

- Parametric blade: chord and twist as cubic Bezier curves over r/R (4 control points each),
  airfoil choice per region (root and tip blend), t/c distribution, sweep and rake of the tip
  region, diameter, blade count, blade azimuths.
- Loft: sections placed on the quarter-chord line, skinned into a closed triangle mesh with a
  rounded tip cap, joined to a hub (M5 shaft bore, hub 13 mm across, 6 mm thick, as the 51466).
- Output through `solid::export::{stl, three_mf}`. The loft is checked watertight.
- A 51466-like reference blade is built from published dimensions (5.1 in, pitch 4.66 in, three
  blades) with an estimated chord and twist, so the baseline runs through the same code.

### 4.7 `prop/optimize.rs`

- Variables: blade count 2 to 6 (integer), diameter up to 131.8 mm (the drone5 frame keeps out
  a 131.8 mm disc plus 3 mm, in a 6.8 mm height band over the bell; both are constants in the
  prop module, not read from `drone5.rs`, which another session edits; tip rake must stay inside
  that band), 8 Bezier values for chord and
  twist, airfoil choice (categorical), t/c, tip sweep and rake, blade azimuth offsets (for uneven
  spacing, with a static and dynamic balance constraint: centre of mass on the axis), and the
  RPM is solved per design to meet the hover thrust.
- Algorithm: differential evolution with integer and categorical handling, seeded runs per blade
  count in parallel (rayon), then a local refine. Multi-objective: scan a weighted sum of hover
  power and hover dBA to trace a Pareto front, plus constraints: full-throttle thrust at least
  the 51466's on the same motor, structure pass, tip Mach under 0.6.
- A diameter sensitivity (5.1 to 5.5 in) is reported apart, as what a larger frame would buy;
  it is not the chosen design.
- The optimiser picks the blade count; the README shows the best design per blade count so the
  choice is visible.

### 4.8 `prop/plot.rs`

Line plots and bar spectra as PNG, drawn with `solid::render::{text, encode}` (no plotting
library is installed). Axes, ticks, labels and legend.

## 5. Data flow

`prop5.rs` loads polars, builds the 51466 baseline, validates it, runs the optimiser, picks the
design (lowest hover dBA among designs within 2 % of the best hover power, or the knee of the
front), then writes the mesh, plots, `results.json` and fills the README tables from it. The
README prose is written by hand, the numbers come from `results.json`.

## 6. Validation

- Polars: NeuralFoil E387 at Re 100k and 200k against the UIUC wind-tunnel data (Selig et al.,
  Summary of Low-Speed Airfoil Data). Target: cl within 0.1 in the linear range, cd within 20 %.
- BEMT: the 51466 point (section 1). A second published 5-inch point if one can be found, else
  the UIUC propeller database (small props such as APC 5x5, measured CT and CP against J and RPM),
  CT within 10 %, CP within 15 %.
- Acoustics: Gutin against the FW-H (formulation 1A) loading term (should agree for a compact blade), BPM
  against the BPM paper's NACA 0012 cases, and the full model against published small-drone rotor
  measurements (for example NASA measurements on small UAS rotors such as the DJI 9450, Zawodny et
  al. 2016) scaled to the case, with the gap stated. There are few published noise spectra for a
  given 5-inch prop; the README says how well the absolute dBA is known (expected plus or minus
  3 to 5 dB) and that the comparison between designs is more reliable than the absolute level.
- Structure: beam frequencies and stresses against a closed-form uniform cantilever.

## 7. CFD check

Docker is down and OpenFOAM is not installed. ViaForm has its own lattice Boltzmann solver
(`fluid/`), without rotating geometry. Planned check: add an actuator-disk body force to
`fluid/` (thrust and swirl from the BEMT radial loads), run the hover slipstream, and compare the
far-wake velocity and the slipstream contraction with momentum theory and the BEMT induced
velocity. This checks the induced flow, not the blade aerodynamics. A blade-resolved rotating
CFD (OpenFOAM MRF or sliding mesh) is out of reach here, and the README says so. The heavy LBM
run waits until after 22:00, when the drone5 run frees the CPU.

## 8. Rules and limits

- Do not touch `generative/examples/drone5.rs`, `generative/src/solid/optimize.rs`,
  `generative/src/solid/stress*.rs`, `generative/src/bin/fea.rs`, `apple/ViaForm.xcodeproj` or
  `docs/handkit`.
- Commits per file list with card VF-46, no `git add -A`, no push without the owner's consent.
- Known modelling limits, all stated in the README: BEMT in hover only (no forward flight), no
  rotor-rotor or rotor-frame interaction (the arm under the disc adds unsteady loading noise in
  reality), no motor noise, incoherent sum for the quad, NeuralFoil accuracy at Re under 30k,
  printed parts are not as stiff or fatigue-proof as moulded ones.

## 9. Testing

Unit tests per module (`cargo test -p viaform-generative prop`): polar lookup and blending,
BEMT against momentum theory for a lightly loaded ideal twist rotor (FM close to the ideal
value), Ning solver convergence, Hanson against Gutin, A-weighting values at 100 Hz, 1 kHz and
10 kHz, beam against closed form, loft watertight and balanced, optimiser finds the known
minimum of a test function with integer variables.
