# Fluid cases (VF-49)

One JSON document, the case, describes a simulation: the fluid, the box and its faces, an
optional refined grid, the bodies with their motion and the loads wanted, far-field noise,
probes and run control. The engine checks it, sizes it, runs it and answers one JSON result.
The same contract serves the Swift app (through the bridge), the agent and the tests.

Code: `fluid/src/case.rs` (schema, validation, estimate, run, jobs), `fluid/src/facade.rs`
(ops), `fluid/src/cases.rs` (templates), `bridge/src/fluid.rs` (C ABI). Tests:
`cargo test --release -p viaform-fluid --test case` and `--test facade`.

## Ops

`viaform_fluid::call(op, params)` from Rust, `vf_fluid_call(op, params_json)` from Swift
(`bridge/include/viaform_fluid.h`, answers `{"ok": result}` or `{"error", "code"}`).

| Op | Params | Result |
| --- | --- | --- |
| `validate` | `{case}` | `{ok, errors[], warnings[], summary}`; never fails on a bad case (errors are data) |
| `estimate` | `{case, mlups_cpu?, mlups_gpu?}` | cells per level, memory, steps, wall time on CPU and GPU |
| `estimate` | `{case \| cases, sweep}` | the first point's estimate plus `sweep {points [{index, case_index, rpm, factor, estimate}], count, slots, wall_cpu_s, wall_gpu_s}` (sums over the points) |
| `run` | `{case}` | the full result, synchronously (blocks the caller) |
| `run` | `{case \| cases, sweep}` | the sweep result (below), synchronously |
| `start` | `{case}` | `{job, case_hash, summary}`; the case runs on its own thread |
| `start` | `{case \| cases, sweep}` | `{job, kind: "sweep", points, slots, summary}`; every point is validated first |
| `poll` | `{job, since?, live_since?}` | `{state, progress, history[since..], next, live_seq}`, plus `live` (the latest live field) when `live_since` is given and older than `live_seq`; state `running`, `cancelling`, `done`, `cancelled`, `failed` (with `error`). A sweep answers `{state, kind: "sweep", fraction, progress, slots, total, finished, points [{index, case_index, rpm, state, progress, error?}]}` |
| `cancel` | `{job}` | asks the run to stop at its next report; the result keeps what was computed |
| `result` | `{job}` | `{state: "running"}`, or `{state, result}`, or the run's error |
| `drop` | `{job}` | cancels and forgets the job |
| `jobs` | `{}` | `[{job, kind ("case" or "sweep"), done, case_hash or points}]` |
| `templates` | `{}` | the templates and their parameters |
| `template` | `{name, params}` | a full case (or `{cases: [a, b]}` for a propeller comparison) |

`run` without a `case` key is the legacy wind tunnel of `docs/fluid/ENGINE.md` (JSON facade),
unchanged. `start`, `poll` and `cancel` are the bridge's job pattern: the app polls about four
times a second with `since` set to the last `next` and gets only the new reports, and with
`live_since` set to the last `live_seq` it gets each new live snapshot once (see `run.live`).
`cancel`, `result` and `drop` take sweep jobs too.

### Sweeps

`sweep {rpm: [..] | factors: [..], body?, parallel?, full?}` runs a body's rotation speed over a
list: `rpm` absolute, `factors` on each case's own rpm (for the two cases of a propeller
comparison, `{cases: [a, b], sweep}`, each prop swept about its own speed). `body` defaults to
the first rotating body. Times tied to the rotation keep their place in revolutions: the
spin-up in seconds, `acoustics.start_s` and `run.averaging.from_s` scale with the revolution
time; a duration in revolutions stays in revolutions. Each point is named `"<name> at <rpm>
rpm"`. At most 64 points; codes `bad_sweep`, `unknown_body`, and any point's own validation code
(the message names the point).

`parallel`: `"auto"` [default], `"sequential"`, `"parallel"` (half the cores' worth of runs, at
least 2) or a number of runs at once. `auto` runs one point at a time on the GPU (one device:
concurrent runs would only queue on it) and for CPU cases above 300,000 cells (each run already
keeps every core busy); smaller CPU cases run a quarter of the cores' worth at once on the
shared thread pool, which they do not fill alone. The slots never exceed what the largest
point's memory allows under `run.max_memory_gb`. `estimate` gives the sum of the points' wall
times, an upper bound when small points share the cores.

Result: `{kind: "sweep", state, slots, points: [{index, case_index, body, rpm, factor, name,
case_hash, state, steps, cancelled, bodies (the full bodies block), acoustics: [{name, oaspl_db,
dba, loudness_sone, sharpness_acum, tones [{harmonic, f_hz, spl_db}]}], warnings, error?,
result? (with full: true)}], curves: [{case_index, body, rpm, points, thrust_n, thrust_sem_n,
power_w, power_sem_w, axis_torque_nm, ct, cp, fm, observers: [{name, dba, oaspl_db,
loudness_sone}]}]}`. Curves are sorted by rpm, one per case, for interpolating a thrust slider
between real points.

From Rust, `case::run_case(&case, RunControl { cancel, progress })` runs with a callback per
report and an `AtomicBool` cancel flag; `case::Job::start(case)` wraps it on a thread.

## Units

Lengths (positions, sizes, cells, radii, diameters, areas in `mm^2` or `m^2`) are in the
case's `units`: `"mm"` (default) or `"m"`. Everything else is SI: m/s, s, Pa (gauge), kg/m^3,
m^2/s, W, C. Rotation speeds are in rpm, angles in degrees. Results are SI (N, N m, W, Pa, dB),
with positions back in case units.

## Schema

Unknown fields are refused (`bad_case`, the message names the field). Defaults are in brackets.
`template` names the template a case came from (informative; results echo it).

```json
{
  "name": "bench A",
  "template": "propeller_bench",
  "units": "mm",
  "fluid": "air",
  "domain": {...},
  "refinement": {...},
  "bodies": [...],
  "acoustics": {...},
  "probes": [...],
  "thermal": {...},
  "run": {...}
}
```

### fluid

- `"air"` or `"water"` at 20 C, or `{"preset": "air", "temperature_c": 35}`. Air: ideal gas at
  1 atm, Sutherland viscosity, `c = sqrt(1.4 R T)`, cp 1005, conductivity a power law. Water:
  Tanaka et al. (2001) density, Vogel viscosity, Marczak (1997) speed of sound, cp 4182.
- `{"rho", "nu", "c"?, "cp"?, "k"?, "temperature_c"?}`: density, kinematic viscosity, speed of
  sound [343], heat capacity [1005], conductivity [Prandtl 0.71].

The resolved values are in `summary.fluid`.

### domain

- `size [x, y, z]`, `origin` [`-size / 2`, the box centred on the origin].
- `cell`: finest cell edge, or `target_cells`: total cells over all levels (the cell follows).
- `faces`: `x_min`, `x_max`, `y_min`, `y_max`, `z_min`, `z_max`, and `default` for the others
  [`slip`]. Each is an object with `type`, or a bare string for the forms without parameters:
  - `{"type": "inlet", "velocity": [u, v, w], "profile": "uniform" | "parabolic"}`: velocity
    inlet (parabolic: `velocity` is the peak, the profile spans every non-periodic transverse
    axis). Ramped from rest over `run.inlet_ramp_s`.
  - `{"type": "outlet", "pressure": 0}`: pressure outlet (gauge Pa), with an absorbing layer.
  - `"far_field"`: open boundary at the reference pressure with an absorbing layer, for bodies
    in still or slowly moving fluid (a bench rotor).
  - `"slip"`, `{"type": "wall", "velocity": [..]}` (moving lid), `"periodic"` (both faces of an
    axis, else `bad_face`).
- `initial_velocity [0, 0, 0]` m/s.
- `sponge`: the absorbing layer lining every `outlet` and `far_field` face (on by default; see
  ENGINE.md, Absorbing layer). After each collision the layer's cells are relaxed toward the
  face's density and a target velocity, `f += sigma(d) (f_eq(rho_t, u_t) - f_eq(rho, u))`
  (Xu and Sagaut 2013), `sigma` rising as `(1 - d / thickness)^2` to `strength` at the face.
  - `thickness`: a length in case units (`200`) or a percentage of the shortest non-periodic
    edge (`"10%"`) [`min(n / 8, 24)` level 0 cells]; `0` turns the layer off. `run.sponge_cells`,
    when given, overrides it in level 0 cells.
  - `strength` [0.1]: relaxation per level 0 step at the face.
  - `velocity` [`"mean"`]: the target velocity is the cell's own velocity averaged in time
    (exponential filter, time constant `filter_s`), as in selective frequency damping (Akervik
    et al. 2006), so sound and passing eddies are absorbed and the mean outflow, a jet or a
    wake, passes. `"none"`: the density only (the sponge before 2026-11-30).
  - `filter_s` [`10 / strength` level 0 steps, 100 at the default strength]: longer averages
    absorb slower eddies and sound better but make the layer resist a developing outflow (it
    adds inertia `strength x filter steps` to the slow part of the flow): in `tests/sponge.rs` a
    jet reaches the face 2 % off a long box's at 100 steps, 30 % low at 400 and 45 % low at 2000.
  The resolved layer is reported in `summary.sponge {cells, thickness, strength, filter_s}`.

### refinement

Static nested boxes with a ratio of 2 per level (`viaform_fluid::multigrid`); `domain.cell` is
the finest cell, level 0 has `cell * 2^levels`. Runs on the CPU hierarchy (`cpu_refined`) or the
GPU hierarchy (`gpu_refined`, `gpu::GpuHierarchy`, built with `--features gpu`).

- `{"type": "auto", "levels": 2, "margin_cells": 12}`: boxes around the swept envelope of every
  bounded body, each `margin_cells` cells of its own level larger than the next finer one. With
  a rotating body the margin is at least 12 (8 let the prop5 disk cross an interface).
- `{"type": "boxes", "boxes": [[min, max], ...]}`: given boxes, coarsest first, nested.

Not yet: thermal on a refined grid, inside-out bodies on a refined grid (`not_available`).

### bodies

```json
{"name": "prop",
 "geometry": {"type": "mesh", "mesh": {"path": "prop.stl"}, "transform": {"axis": [0, 0, 1], "angle_deg": 30, "translation": [0, 0, 5]}},
 "inside_out": false,
 "motion": {"type": "rotation", "rpm": 6000, "axis": [0, 0, 1], "center": [0, 0, 0], "spin_up_revolutions": 1},
 "outputs": {"thrust_direction": [0, 0, 1], "rotor": {"diameter": 127, "blades": 2}},
 "temperature_c": null}
```

- `geometry`: one shape or a list (their union), in case units. Shapes are `box {min, max}`,
  `sphere {center, radius}`, `cylinder {center, axis, radius, length?}` and `mesh {mesh,
  transform}` where `mesh` is `{"path"}` (binary or ASCII STL, loaded when the case is read),
  `{"stl_ascii"}` or `{"vertices", "triangles"}`, and `transform` is `rotation` (quaternion
  `[w, x, y, z]`) or `axis` + `angle_deg`, then `translation` and `scale`.
- `inside_out`: solid outside the geometry, fluid inside (a pipe, a duct, an enclosure). Fixed
  bodies only.
- `motion` (physical units, converted to lattice units by the engine):
  - `"fixed"` [default].
  - `rotation {rpm, axis [0,0,1], center [0,0,0], velocity [0,0,0] m/s, spin_up_s |
    spin_up_revolutions [1]}`: steady rotation, right-handed about `axis`, optionally
    translating, with a smoothstep spin-up.
  - `translation {velocity, ramp_s [0], center?}`.
  - `schedule {axis, center, samples: [{t_s, angle_deg, displacement}]}` or
    `schedule {axis, center, rpm: [[t_s, rpm], ...]}` (an rpm log, integrated to angles).
  - `wall` on any moving motion (`rotation`, `translation`, `schedule`): `"bounce_back"`
    [default, re-voxelized every step with interpolated bounce-back and refill] or `"psm"`
    (partially saturated cells, Noble and Torczynski 1998: each cell near the body gets a
    solid fraction from 4 x 4 x 4 sub-samples of the geometry and the collision blends fluid
    and solid operators, so a moving wall changes the fraction smoothly and no cell flips).
    PSM removes most of the step jitter of the loads and the pressure pulses of flipping
    cells (measured in `docs/fluid/ENGINE.md`, "Partially saturated walls"), but it is a
    diffuse wall: thin parts (a blade two to three cells thick) are partly permeable and their
    loads come out lower than with bounce-back. CPU only: a case with a PSM body runs on the
    CPU whatever `run.backend` says, with the warning `gpu_unsupported` when the GPU is built
    in.
- `outputs`:
  - `loads` [true]: false drops the body from the reports (and a fixed one joins the static
    solids).
  - `torque_about`: torque reference point of a fixed or translating body [its centre].
  - `thrust_direction` [the motion axis].
  - `rotor {diameter, blades?}`: CT, CP, FM, tip speed, tip Mach, advance ratio; `blades` sets
    the blade-passing frequency for the acoustic tones.
  - `reference {area, length?, velocity?, drag_direction?, lift_direction?}`: drag, lift, cD,
    cL and the Reynolds number (velocity [the free stream], drag along the free stream, lift
    along +z made normal to it).
- `temperature_c`: held at this temperature when `thermal` is on (fixed bodies).

How bodies run: a fixed body is voxelized once as a static solid when it is inside-out, has
`loads: false`, is the only fixed body with loads, or thermal is on; its loads come from the
static momentum exchange. Every other body (moving bodies, and fixed bodies when several need
separate loads) runs on the moving-body path, a fixed one with zero speed.

### acoustics

Ffowcs Williams and Hawkings, Farassat 1A (`viaform_fluid::acoustics`).

```json
{"surfaces": [{"type": "permeable_cylinder", "center": [0, 0, 0], "axis": [0, 0, 1], "radius": 76, "length": 76}],
 "observers": [{"name": "1 m at 135 deg", "position": [707, 0, -707], "frame": "domain"}],
 "sample_every": null, "start_s": null, "rotor": null, "harmonics": 5, "psychoacoustics": true, "signals": true}
```

- Surfaces: `permeable_box {center, half, panels?}`, `permeable_cylinder {center, axis, radius,
  length, n_theta?, n_axial?, n_rings?, caps?}` (panel counts default from the cell size;
  `caps` `both` [closed], `end` keeps only the `+axis` cap, `start` only the `-axis` cap,
  `none`: open the end a wake or jet leaves through, since FW-H counts the turbulent flux
  crossing a cap as sound), and
  `solid {body, max_panels [20000]}` on a body's wall (boxes, cylinders and spheres as panel
  sets, meshes as triangles or, above `max_panels`, triangles clustered per cell and per
  dominant normal direction). Several surfaces add up at each observer.
- Observers (any distance, outside the domain is fine): `frame` `"domain"` (fixed with the box:
  a bench or tunnel microphone) or `"medium"` (fixed in the still air the domain's free stream
  moves through: a ground microphone under a flying vehicle, Doppler shifted).
- `sample_every` steps [as often as needed for 4 samples per period of the highest harmonic,
  at most 4096 samples]; `start_s` [the start of the averaging window, pulled earlier (never
  before the rotor's spin-up ends) when that leaves fewer than 4 blade passages]; `rotor`: the
  body whose blade harmonics are fitted [the first with `outputs.rotor.blades`].

Record length, checked before the run by `validate`, `estimate` and `start`: the record should
hold at least 4 blade passages (`MIN_ACOUSTIC_PASSAGES`) after the spin-up. Under that, the
warning `short_acoustic_record` gives the passages held and the revolutions to run (`data
{passages, record_s, minimum_passages, revolutions_needed}`); levels and tones are still
computed. When the record cannot give any far-field signal (under 20 source samples, or not
longer than the time sound takes to cross the surface), the same code says so with `data
{skipped: true, ..}`, nothing is recorded, and the result's `acoustics` keeps the surfaces with
`skipped` (the reason) and each observer `error: "record too short"`, without
`acoustics_failed`. A run stopped early (cancelled, converged) with too few samples gets the
same warning after the run. A signal under 32 samples keeps its OASPL and tones, with `dba`
null and no spectrum.

Sampling: permeable panels take density `rho0 + p' / c0^2`, velocity and gauge pressure from
the flow at their centroids; solid panels take the pressure one cell out along the normal and
follow the body's pose. The density follows the fluid's sound speed, not the lattice's (the
lattice runs a slower sound speed, set by the lattice Mach number).

### probes

- `point {name, position, every?, quantities}`, `line {name, from, to, points, every?,
  quantities}`: time series every `every` steps [`run.record_every`].
- `plane {name, axis, at, min? [u, v], max?, spacing?, every?, quantities}`: slices normal to
  `axis` over the two other axes in order (x then z for a y plane), spacing [the finest cell,
  at most 512 points a side]. One slice at the end, or one every `every` steps.
- `quantities` [all]: `velocity` (3 values, m/s), `pressure` (gauge Pa), `vorticity`
  (magnitude, 1/s, central differences one finest cell apart).
- On `gpu_refined` a probe reads the nearest owned cell of the finest level holding it (the
  CPU backends interpolate).

### thermal

`{"inlet_c"?}`: forced convection with the D3Q7 passive temperature solver; bodies with
`temperature_c` are held there, other solids are adiabatic. CPU, uniform grid, fixed bodies.
Above a cell Peclet number `u dx / alpha` of about 10 (warning `thermal_peclet`) fronts stay
bounded (the limiter of f5353c3: no overshoot or undershoot) but are under-resolved, about 2
cells wide.

### run

- `duration`: one of `seconds`, `revolutions` (of `body`, default the first rotating body),
  `steps`, `flow_throughs` (box lengths along the free stream) [3 revolutions with a rotor,
  else 2 flow-throughs].
- `mach` [0.1]: lattice Mach number of the fastest speed (inlet, wall, body or blade tip). It
  sets the time step: `dt = mach * dx / (sqrt 3 * u_ref)`. At most 0.3.
- `les`: `"auto"` [Smagorinsky 0.14 when the relaxation time is under 0.55], `"on"`, `"off"`
  or a constant.
- `collision`: `"regularized"` [default] or `"bgk"`.
- `backend`: `"auto"` [the GPU when built in, found, and the case has no thermal (a refined
  case runs on the GPU hierarchy); else the CPU], `"cpu"`, `"gpu"` (falls back to the CPU with
  the warning `gpu_unavailable` or `gpu_unsupported`). A case with a thermal field or a body
  on `motion.wall: "psm"` runs on the CPU.
- `convergence {tolerance, check_every [100]}`: stop when the relative velocity change between
  two checks falls under `tolerance`.
- `averaging`: one of `last_fraction` [0.5], `from_s`, `last_revolutions`.
- `live {every_steps?, every_s?, probes?, quantities?}`: a live field during the run, a
  snapshot every `every_steps` steps or `every_s` seconds of wall time [2 s when neither], and
  at the end. A snapshot is `{seq, step, t_s, slices: [{probe, ..slice}], points: [{probe,
  type, points, quantities, values_per_point, data}]}`, slices and point values f32 base64 as in
  the results; `probes` [all] by name (`bad_probe` for an unknown one), `quantities` of the
  slices [`["velocity"]`, cheap; points keep their own]. Snapshots come with a progress report
  (not kept in the history); `poll` with `live_since` returns the latest. The propeller and
  external aero templates set `{"every_s": 2}`.
- `series_filter`: `"passage"` [default] adds to each rotating body's series a low-pass
  `filtered {kind, period_s, t_s, force_n, torque_nm, axis_torque_nm, thrust_n, power_w}`, the
  means per blade passage (per revolution without `blades`) from the start; `"none"` leaves it
  out.
- `record_every` (load series) [about 2000 points], `progress_every` [about 200 reports, at
  most 500 steps apart], `max_cells` [50e6], `max_memory_gb` [24], `inlet_ramp_s` [the smaller
  of one flow-through and a quarter of the run], `sponge_cells` [`min(n / 8, 24)`, prefer `domain.sponge.thickness`].

## Validation

`validate` answers every problem it finds; `estimate`, `run` and `start` fail with the first.
Codes are stable; messages are written for the user.

| Code | When |
| --- | --- |
| `bad_case` | the JSON does not match the schema (unknown field, wrong type) |
| `bad_fluid`, `bad_domain`, `bad_face`, `bad_motion`, `bad_outputs`, `bad_refinement`, `bad_run`, `bad_duration`, `bad_averaging`, `bad_probe`, `bad_surface`, `bad_geometry` | a value out of range, with its path |
| `duplicate_body`, `unknown_body` | body names |
| `no_velocity_scale` | nothing moves (no inlet, wall, initial velocity or moving body) |
| `no_duration` | no duration and nothing to derive one from |
| `mach_too_high` | `run.mach` above 0.3 |
| `supersonic` | the fastest physical speed at Mach 0.9 or more in the fluid |
| `cell_budget` | more cells than `run.max_cells`; the message gives the memory on CPU and GPU |
| `memory_budget` | more memory than `run.max_memory_gb` |
| `body_outside_domain` | a body's swept box is outside the box |
| `body_crosses_domain` | a body's swept box (over the whole run, rotation and translation included) reaches a non-periodic face |
| `probe_outside_domain`, `surface_outside_domain` | probes and permeable surfaces must lie in the box |
| `no_observers`, `no_surfaces` | acoustics without them |
| `not_available` | a combination not built yet (moving inside-out body, thermal with moving bodies or refinement, inside-out body with refinement) |

Run-time errors: `diverged` (non-finite field or lattice speed above 0.5; the message suggests
finer cells, a lower `run.mach` or LES), `gpu_unavailable` (no GPU at run time), `unknown_job`,
`panic`.

Warnings carry `code`, `message`, `path` and, for some, `data` (the numbers behind the
message). `compressibility` (the fastest physical speed, a blade tip or an inlet, above Mach
0.3), `under_resolved` (relaxation time near 1/2 without LES, or so close that the results rest
on the LES model; or a rotating body's blade thinner or shorter than 4 finest cells at 75 %
radius, measured from its geometry: the section of the cylinder at 0.75 of the largest radius,
cut by rays along the axis, each blade measured along its principal axes, thickness the
smaller of its cross extent and 1.5 times area over chord; `data {feature: "blade", radius,
blades_found, thickness, chord, thickness_cells, chord_cells, finest_cell, minimum_cells,
cell_for_thickness, cell_for_chord, suggested_cell}`, and the message gives the finest cell
and cells per diameter that fix each), `thin_axis` (under 3 cells on a non-periodic axis), `inlet_outflow`,
`gpu_unavailable`, `gpu_unsupported`, `acoustic_aliasing`, `short_acoustic_record`,
`thermal_peclet`, `thermal_no_source`, `combined_static_loads`, `acoustics_failed`.

`summary`: resolved fluid, cells and cells per level, grid, levels, finest and coarsest cell,
`dt_s` (level 0) and `finest_dt_s`, steps, duration, averaging start, reference speed, lattice
and physical Mach numbers, relaxation time, Smagorinsky constant, collision, backend, periodic
axes, static bodies, acoustic sampling, blade-passing frequency.

## Estimate

```json
{"cells": 77312, "cells_per_level": [6144, 32768, 38400], "grid": [16, 16, 24], "cell": 7.9375,
 "steps": 874, "dt_s": 4.58e-5, "duration_s": 0.04, "updates": 1.97e8,
 "memory_cpu_gb": 0.026, "memory_gpu_gb": 0.014, "wall_cpu_s": 9.8, "wall_gpu_s": null,
 "mlups_cpu": 20, "mlups_gpu": 150, "backend": "cpu_refined", "warnings": []}
```

`updates` counts level `l` cells `2^l` times per level 0 step (finer levels take smaller
steps). Memory: 336 bytes per cell on the CPU, 180 on the GPU, 225 on the GPU hierarchy (as allocated
on the prop5 plans: `RefinementPlan::gpu_memory_bytes` counts 177 and misses the moments,
coupling lists and boundary slots, about 20 %). Throughput: 20 MLUPS on the CPU (18 threads on
the loaded machine of 2026-11-29), 1250 MLUPS on the GPU without moving bodies and 150 with
moving mesh bodies (host re-voxelization bounds it; `docs/fluid/ENGINE.md`, Performance). The
GPU hierarchy: 1200 MLUPS of cell updates, plus 3.9 ns per cell of the finest level per finest
substep for the host re-voxelization of a moving body (measured, a898f92: the prop5 hover plan
at 0.5 mm, 5.6 M cells, gives 250 ms per level 0 step against 244 measured, 0.6 h for 10
revolutions; at 0.3 mm, 16.5 M cells, 801 ms against 816, 3.5 h). Pass `mlups_cpu`,
`mlups_gpu` to use your own (then the body term is left out). `wall_gpu_s` is null when the
case cannot run on the GPU (thermal).

## Results

```json
{"name", "template", "case", "meshes", "summary", "steps", "time_s", "converged", "cancelled", "residual",
 "series": {"t_s": [...], "bodies": [{"name", "force_n": [[x, y, z], ...], "torque_nm", "axis_torque_nm", "thrust_n", "power_w"}]},
 "bodies": [{"name", "samples", "force_n", "force_std_n", "torque_nm", "torque_std_nm", "torque_about",
             "axis", "axis_torque_nm": {"mean", "std"}, "thrust_n": {...}, "power_w": {...}, "rpm",
             "rotor": {"diameter", "blades", "ct", "cp", "fm", "tip_speed_ms", "tip_mach", "advance_ratio"},
             "drag_n", "lift_n", "cd", "cl", "reynolds"}],
 "averaging": {"from_step", "from_s", "to_s", "window_used"},
 "faces": {"faces": [{"face", "type", "mean_pressure_pa"}], "pressure_drop_pa"},
 "probes": [...], "acoustics": {...}, "thermal": {...}, "warnings": [...], "provenance": {...}}
```

`case` is the case as run (`Case::to_json`, its hash is `provenance.case_hash`) and `template`
its template name, so a stored result can be drawn alone. Meshes loaded from a file appear in
the case by path, and in `meshes: [{body, shape, path, vertex_count, triangle_count, vertices,
triangles}]` inline (vertices f32 x y z, triangles u32, little-endian base64, in the mesh frame
before the shape's transform).

Load noise: every body has `force_sem_n`, `torque_sem_nm` and `sem` in `axis_torque_nm`,
`thrust_n` and `power_w`: the standard error of the mean over the blocks of the averaging
window, `blocks {kind, steps, period_s, count}`, blade passages for a rotor with `blades`
(`blade_passage`), revolutions for one without (`revolution`), 16 batches of the window for a
fixed body (`batch`). Complete blocks only; null under 2. The per-step `std` stays the spread of
the raw loads (a moving staircase wall makes it large: thrust 0.0026 N with a std of 0.042 on
the sample rotor); `sem` is the uncertainty of the mean to show as the ± .

Load conventions: force and torque are those of the fluid on the body (torque about the motion
centre, or `torque_about`). `axis_torque_nm` is the torque about the body's own axis, negative
when the fluid resists the rotation. `power_w = -axis_torque * omega` is the shaft power the
motion delivers, positive for a driven rotor. `thrust_n` is the force along the thrust
direction. `CT = T / (rho n^2 D^4)`, `CP = P / (rho n^3 D^5)` with `n` in rev/s,
`FM = CT^1.5 / (sqrt 2 CP)` (null unless both are positive). Means and spreads are over the
averaging window (`window_used: "averaging"`; a run stopped before it, by convergence or
cancellation, averages since the last check, `"last_check"`).

Probes: points and lines give `t_s`, `points`, `quantities`, `values_per_point` and `data`, f32
little-endian base64, per time then per point then the quantities in order. Planes give
`slices`, each `{t_s, axis, at, origin, spacing, dims [nu, nv], axes, velocity, pressure,
vorticity}` as f32 base64 with the first axis fastest, NaN in solids.

Acoustics: per observer `oaspl_db`, `dba`, `thickness_oaspl_db`, `loading_oaspl_db`, `spectrum`
(Welch narrowband, at most 1024 points), `third_octaves`, `tones` at the blade harmonics
`m * BPF` (`f_hz`, `spl_db`, `amplitude_pa`, `phase_rad`), `psychoacoustics` (loudness in sone
and phon, sharpness in acum, tonality, annoyance), and `signal {t0_s, dt_s, pressure_pa}` (f32
base64); plus the surfaces (panels, samples) and the medium.

Thermal: `heat_w {mean, std}` from the heated bodies to the fluid, `max_fluid_c`,
`min_fluid_c`, `outlet_mean_c`, `inlet_c`, `bodies_c`.

Provenance: engine, version, `case_hash` (FNV-1a 64 of the canonical case JSON; meshes keep
their triangles in load order since 278a6e8, so a reloaded case hashes the same, and a mesh
with its triangles in another order is another case), backend (`cpu`, `cpu_refined`, `gpu`,
`gpu_refined`), `gpu_built`, `wall_s`,
threads, measured MLUPS.

## Templates

`template {name, params}`; every parameter has a default (`templates` lists them).

- `propeller_bench`: a propeller on a static thrust bench. Mesh in mm with the hub at the
  origin (default a built-in test rotor of pitched plates), `rpm` [6000], `diameter_mm` [127],
  `blades` [2], `axis` and `thrust_direction` (along x, y or z) [+z]. The box is 7 D across and
  14 D along the axis, with 11 D of wake opposite the thrust and 3 D ahead, far-field faces
  lined with a 1.5 D absorbing layer (`domain.sponge`, velocity target `mean`; the old 4 D by 6 D
  box let the hover jet stagnate 4 D down and recirculate into the rotor, see
  `docs/fluid/runs/prop5_0p5mm_sponge/README.md`; the extra volume is level 0 cells, 0.2 % more
  cell updates at 5 levels), auto
  refinement (`levels` [2], margin 12, finest cell `D / cells_per_diameter` [32]), 4 revolutions
  averaged over the last 2.5. FW-H surface by `fwh` (record placed by the engine):
  `open_cylinder` [default], radius 0.6 D, from 0.3 D ahead of the disc to 1.2 D down the
  wake, open where the wake leaves (`caps: "end"`), so the wake's turbulent flux is not
  counted as sound; `closed_cylinder`, the closed 0.6 D by 0.6 D cylinder, whose downstream
  cap the wake crosses (kept for comparison); `solid`, on the blades (loading and thickness
  noise only, no broadband from the wake). Observers at `observer_distance_m` [1] and
  `observer_angles_deg` [135, 90] from the thrust direction. `slice` [true]: a `mid plane`
  probe through the hub holding the rotor axis and the observers' radial direction (normal y
  for a z axis, z for x, x for y; velocity, pressure, vorticity) and `run.live` every 2 s.
  `compare: [{overrides A}, {overrides B}]` gives `{cases: [a, b]}`: two props side by side are
  two separate runs on identical boxes, so neither disturbs the other's inflow or masks its
  noise, and each gets the finest grid around itself; compare the two results' `bodies` and
  `acoustics` blocks.
- `external_aero`: a body (`geometry`, default a 50 mm sphere) in a tunnel along `direction`
  [+x] at `velocity` [10 m/s]: 3 L ahead, 8 L behind, 3 L to the sides (L the largest
  extent), `cells_per_length` [16], `reference_area_mm2` [frontal bounding box], a mid-plane
  slice, `refine` [false] for two auto levels.
- `channel`: `kind` `plates` (2D, parabolic inlet), `duct` (square, parabolic inlet) or `pipe`
  (round, an inside-out cylinder, uniform inlet); `length_mm`, `height_mm` (or diameter),
  `mean_velocity`, `cells_across`, water by default; a profile line and a centre point.
- `cooling`: a heated block (`block_mm`, `block_c` [60]) in an air stream (`velocity` [0.2],
  `inlet_c` [25]), CPU, thermal on.

## Validation of the case API (2026-11-29, `cargo test --release -p viaform-fluid --test case`)

11 tests, 45 s on the loaded machine (plus `gpu_backend_matches_cpu` with `--features gpu`).

| Test | Result |
| --- | --- |
| Taylor-Couette, 2D, R1 8 mm rotor in an inside-out R2 16 mm stator, 1 mm cells | torque -6.995e-7 N m vs analytic -6.863e-7 (+1.9 %), power = -torque * omega |
| Same on the GPU backend | torque within 0.01 % of the CPU |
| Sphere Re 10, D 8 cells, 48 x 32 x 32 tunnel | drag within 0.2 % of the legacy `run` op; cD 5.20 vs Schiller-Naumann 4.15 (tunnel blockage) |
| Two-blade test rotor, FW-H permeable cylinder, observer 1 m in plane, tip Mach 0.25 | BPF tone 39.5 dB, shaft-frequency tone 10.1 dB |
| Plane Poiseuille, plates 10 cells apart, Re 25 | dp over 50 mm 6.23 Pa vs 12 mu U L / H^2 = 6.00 (+3.8 %), centre speed 1.006 x 1.5 U |
| Cooling block, 0.05 m/s air, cell Peclet 4.6 | heat 0.17 W to the fluid, outlet 26.7 C above the 25 C inlet, fluid 23.6 to 56.8 C |
| Propeller bench template, 3 levels, test rotor | runs on `cpu_refined`; shaft torque 0.01209 N m vs 0.01208 on the uniform finest grid (0.1 %), thrust within 1 % |
| Cancellation, determinism, schema round trip, validation codes, estimate | pass |

## Limits and next steps

- The GPU backends have no temperature yet; such cases run on the CPU.
- `motion.wall: "psm"` is not ported to the GPU yet; such cases run on the CPU.
- Thermal: CPU, uniform grid, fixed bodies; above a cell Peclet number of about 10 (forced air
  convection on millimetre cells is 50 to 200) fronts are bounded by the limiter but about 2
  cells wide.
- A moving body on a thin periodic axis: the solver sweeps a window that starts below the
  domain in wrapped coordinates, so the case API sweeps the whole grid for such bodies
  (`lattice_body`). Correct, slower on large grids.
- FW-H on permeable surfaces sees the broadband pressure noise of moving staircase walls; the
  steady loading tone of a low tip Mach rotor (0.03 in the test) is far below it (Bessel
  factor `J_B(B M)`). Measured on prop5 (0.3 and 0.5 mm, `docs/fluid/runs/`): 97 to 104 dB
  at 1 m on permeable surfaces and 90 dB on the blades, against 54 dBA from the BEMT, so
  far-field levels of moving voxelized walls are a noise floor, not a prediction.
  `motion.wall: "psm"` (2026-11-29, CPU) is the partially saturated wall model meant to lower
  that floor; see its measured gains and limits in `ENGINE.md`.
- The GPU backend steps one at a time during the inlet ramp (the face is set every step).
