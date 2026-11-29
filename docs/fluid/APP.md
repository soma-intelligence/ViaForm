# Fluid workspace in the app (VF-49)

The Simulate stage has a Flight / Fluid switch at its top left. Fluid opens the workspace that
drives `vf_fluid_call` (docs/fluid/CASE.md): Mac with a Fusion-like ribbon (CASE, PART, SOLVE,
VIEW panels under SETUP / RUN / RESULTS tabs) and a side panel; iPad in the same layout, iPhone
and compact Mac windows with the panel in a sheet over the 3D view.

Code: `apple/Shared/Fluid/` (engine wrapper, model, results, scene, audio, views, self test),
`apple/Desk/FluidRibbon.swift` (Mac ribbon). Registration: `ProjectWindow.content` and
`TouchRootView.stageView` (`case .simulation where FluidModel.shared.shown`), the switch in
`SimulationView`, `--fluid` in `Workspace.fromLaunchArguments`, `FluidSelfTest` in `SelfTest`.

## Flow

- Setup: a template (`templates`, `template`), the part (built-in body, a body of the open
  design sent as inline triangles, or an STL file copied to the app's caches and passed by
  path), fluid (air, water at a temperature, or custom rho, nu, c), motion (rpm and axis, or the
  free stream), grid (template automatic, or cells per diameter and levels), FW-H observers,
  run length (auto, revolutions or flow-throughs, seconds), backend (auto, GPU, CPU). Every edit
  rebuilds the case and runs `validate` then `estimate` off the main thread; errors and warnings
  are listed with their codes (a tip Mach above 0.3 shows `compressibility`), errors disable Run.
  The app adds a mid-plane velocity slice (`probes: plane`) through the rotor axis or the stream
  when the template has none.
- Run: `start`, then `poll` every 250 ms with `since`; the run pane shows step, simulated time,
  residual, phase, elapsed and remaining time and a live thrust chart. Cancel calls `cancel`;
  the result keeps what was computed. Jobs are dropped once their result is read.
- Results: loads (thrust, shaft torque and power with spreads, CT, CP, FM, tip Mach; drag, lift,
  cD, cL, Reynolds; pressure drop; heat), the slice as a colour map in 3D with the bodies turning
  400 times slower than simulated, point probes, the FW-H surface, and per observer dB(A),
  OASPL, the narrowband spectrum with the blade tones, loudness, sharpness, tonality and
  annoyance. Listen plays the observer's FW-H pressure signal (the facade returns it as
  `signal`), resampled to 44.1 kHz and looped, level normalised. A result without a signal is
  synthesised from the tones (amplitude, phase) plus noise filling each third-octave band to its
  level, and the panel says so.

## Comparison and thrust sweep

`compare: [A, B]` on the propeller bench gives two cases on identical boxes; the app runs them
one after the other and shows both props side by side with their slices and a table of B
against A (thrust, power, torque, FM, dB(A), loudness).

The facade has no rpm sweep. With Thrust sweep on, the app runs each propeller again at 80, 90,
110 and 120 % of its rpm (one job each, queued), then reads power, rpm and dB(A) at the thrust
on the slider by linear interpolation between the runs of each propeller (`FluidSweep`). The
estimate readout multiplies the time by the number of runs.

## The prop5 example

Example: prop5 vs Gemfan 51466 loads `docs/generative/prop5/prop5.stl` (4 blades, 10,917 rpm)
against `docs/generative/prop5/baseline51466.stl` (3 blades, 14,233 rpm), both 131.8 mm, axis
+z, from the bundle (`scripts/bundle-source-data.sh` copies the two STL files when they exist;
they are generated and gitignored). The same call is in `docs/fluid/examples/prop5_vs_51466.json`.
On the default grid (32 cells per diameter, 2 levels) each case is about 0.2 M cells and 45 s on
the CPU per the estimate. The rotation sense is the template's (positive rpm, right-handed
about +z): if a run gives negative thrust, the mesh turns the other way and the rpm sign flips.

## Launch flags

`--fluid` (open the workspace), `--fluid-example=prop5`, `--fluid-sample-result` (the stored
small result, `apple/Shared/Fluid/FluidSampleResult.json`, a renderer fixture),
`--fluid-panel` (open the sheet on narrow layouts), `--fluid-snapshot=<png>` (Mac window
capture after 4 s), `--fluid-render=<png>` (Mac off-screen render of the workspace at 1600 x 1000,
works with a locked screen, then quits). Screens: `docs/fluid/screens/`.

## Facade gaps met

Closed in the engine (docs/fluid/CASE.md); the app can drop its workarounds when it adopts them:

- Live field: `run.live` (the propeller and external aero templates set it, every 2 s) and
  `poll` with `live_since` return the latest slices and probe values during the run.
- rpm sweep: `start` / `run` / `estimate` with `sweep {rpm | factors, parallel}`, also on the
  two cases of `compare`; the result has per-point loads and acoustics and `curves` per case.
- Results echo `case` and `template`, and inline the meshes loaded from a path (`meshes`).
- The propeller template has a `mid plane` slice through the rotor axis by default.
- Acoustic records follow the revolutions; a short one is a `short_acoustic_record` warning in
  `validate` and `estimate`, never `acoustics_failed`.
- Loads carry `sem` over blade passages and a passage-mean `filtered` series.
- `under_resolved` with `data` when the blade at 75 % radius spans under 4 finest cells.
- Refined cases run on the GPU (`gpu_refined`).
