# ViaForm fluid engine

Crate `fluid/` (`viaform-fluid`). Lattice Boltzmann (LBM) flow on the same cubic voxels as the
generative engine, for drone rotor and frame aerodynamics, cooling airflow over ESCs and motors,
forced convection in enclosures, and later fluid and thermo-fluid topology optimisation on one
voxel grid. CPU, f64, rayon; the kernel is one local pass per step, so it maps to a wgpu compute
shader later. The solver runs in lattice units; `units.rs` converts to SI at the boundary.

## Method

| Piece | What it does | Code |
|---|---|---|
| Lattice | D3Q19, second-order equilibrium `w_i rho (1 + 3 c.u + 4.5 (c.u)^2 - 1.5 u^2)`, `cs^2 = 1/3` (Qian, d'Humieres and Lallemand 1992). | `lattice.rs` |
| Storage | Two buffers (pull from `f`, write `f2`, swap). Structure of arrays inside each z plane: index `((z * 19 + q) * ny + y) * nx + x`, so one z plane of all 19 directions is one contiguous slab. 2 x 152 bytes per cell (f64): 128^3 takes 640 MB. | `solver.rs` |
| Step | Fused pull-stream-collide: each fluid cell gathers `f_q(x - c_q)` from the previous post-collision state, applies the boundary rule on every link that crosses a wall or a solid, collides and writes its own 19 values. Cells are pre-classified (bulk, edge, solid) so bulk cells take a branch-free gather. | `Pass::plane` |
| Parallelism, determinism | rayon, one task per z plane (`par_chunks_mut` over the slabs). Each output value is a pure function of the previous buffer, so results are bitwise identical on any thread count (tested 1, 2, 5, 16 threads, and 1 vs all cores in the example). Forces, torques and the convergence norm are summed per plane, then over planes in z order. | `Solver::step` |
| BGK | Single relaxation time, `nu = (tau - 1/2) / 3` (Bhatnagar, Gross and Krook 1954; Qian et al. 1992). | `collide` |
| Regularized (default) | The non-equilibrium part is replaced by its projection on the second-order Hermite polynomial before relaxing, `f_i = f_eq_i + (1 - 1/tau) (w_i / (2 cs^4)) Q_i : Pi_neq` (Latt and Chopard 2006). Filters the ghost modes that make BGK blow up near `tau = 1/2`; same viscosity as BGK. With Guo forcing the first-order non-equilibrium moment `j - rho u = -F/2` is kept and relaxed as well, otherwise the projection loses `(1 - 1/(2 tau)) F / 2` of the force (found by the Poiseuille test: 12.5 % low before the fix). | `collide` |
| LES | Smagorinsky, `nu_t = (Cs dx)^2 |S|`, with `|S|` from the local non-equilibrium stress, which gives `tau = (tau0 + sqrt(tau0^2 + 18 sqrt(2) Cs^2 |Pi_neq| / rho)) / 2` per cell, no finite differences (Hou, Sterling, Chen and Doolen 1996). Off by default; the facade turns it on (Cs 0.14) when `tau < 0.55`. | `collide` |
| Body force | Guo, Zheng and Shi (2002): `u = (j + F/2) / rho`, source `(1 - 1/(2 tau)) w_i [3 (c_i - u) + 9 (c_i.u) c_i] . F`. Uniform force density (`Config.body_force`), or one force per cell (`Solver::set_force_field`, same forcing with each cell's own `F`; it replaces the uniform force while set). A uniform field gives the same flow as `body_force` to 1e-12 (test `uniform_force_field_equals_body_force`, measured 0), and a local field puts exactly its momentum into a periodic box (test `local_force_field_momentum_balance`). | `collide`, `Solver::set_force_field` |
| Solid voxels | Halfway bounce-back on every link into a solid voxel (wall half a cell from the fluid cell centre), `f_i(x) = f*_opp(x)`. Second order for walls aligned with the grid, staircase for curved ones. | `Pass::pull_edge` |
| Curved walls | Linear interpolated bounce-back (Bouzidi, Firdaouss and Lallemand 2001) on links whose wall distance is known: `q < 1/2`: `f_i = 2q f*_opp(x) + (1 - 2q) f*_opp(x + c_i)`; `q >= 1/2`: `f_i = f*_opp(x) / (2q) + (2q - 1) / (2q) f*_i(x)`. The distances come from exact ray hits on the shape primitives (box, cylinder, sphere); voxel masks and densities stay halfway. Links stored sorted by `(cell, q)`, looked up only on edge cells. | `Solver::set_wall_distance`, `geometry::wall_distance` |
| Moving wall | Bounce-back with Ladd's (1994) momentum term `+ 6 w_i rho c_i . u_w`. | `Face::Wall` |
| Velocity inlet | The same moving-wall rule carrying the inlet velocity (Kruger et al. 2017, 5.3.3), uniform or parabolic (`4 s (L - s) / L^2` across each non-periodic transverse axis). The profile is evaluated where each link crosses the inlet (`x - c/2`), not at the cell centre: the difference between the two diagonal links carries the inflow's shear, and dropping it made a 1.5 % centreline overshoot develop over the first 20 cells (and 0.5 % too much cD on the cylinder). Link-wise, so it needs no face-specific Zou-He algebra and works on any face. | `Face::Velocity` |
| Pressure outlet | Anti-bounce-back at density `rho_w`, `f_i(x) = -f*_opp(x) + 2 w_i rho_w (1 + 4.5 (c_i.u)^2 - 1.5 u^2)`, `u` the cell's velocity (Kruger et al. 2017, 5.3.4). Chosen over Zou-He for the same reason as the inlet: one rule for every face and edge. | `Face::Pressure` |
| Absorbing layer (sponge) | Optional layer of `cells` cells in front of every pressure face (outlets and far field), applied after the collision: `f += sigma(d) (f_eq(rho_t, u_t) - f_eq(rho, u))`, `sigma = strength (1 - d / cells)^2` at `d` cells from the face. This is the absorbing layer of Xu and Sagaut (2013) for weakly compressible LBM: relaxing toward a target equilibrium damps the acoustic and vortical parts of the outgoing field over a smooth ramp instead of asking the face to be non-reflecting. `rho_t` is the nearest face's density. The target velocity is not rest (which would brake the outflow and block a jet) but the cell's own velocity low-pass filtered in time, `u_t += (u - u_t) / T` each step, the target state of selective frequency damping (Akervik et al. 2006): fluctuations faster than `T` (sound, passing eddies, a starting vortex) are absorbed, the mean outflow goes through untouched (for a steady flow `u_t = u` and only the density relaxes). `T = None` gives the older density-only sponge (`u_t = u`). The average is one `[f64; 3]` per cell (f32 vec4 on the GPU), allocated only on solvers with a pressure face, and restarts from the velocity field at `init` or when the layer is set. On a refinement hierarchy every level touching a pressure face gets the same physical thickness and filter time (`cells << l`, `T << l` of its own steps). Same arithmetic on the GPU (`step.wgsl`, written as `s w_q ((rho_t - rho) + rho_t P(u_t) - rho P(u))` so the density difference survives f32). | `Solver::set_absorbing_layer`, `Solver::set_sponge` (density only), `Hierarchy::set_absorbing_layer`, `GpuSolver` and `GpuHierarchy` likewise |
| Free slip, periodic | Specular reflection (a population leaves the cell shifted by the tangential part of `c`, mirrored); periodic faces wrap. Edges and corners take the face with the highest priority: wall, inlet, outlet, slip. | `Face::Slip`, `Face::Periodic` |
| Porosity | Per-voxel partial bounce-back `n_s` in [0, 1] (Walsh, Burwinkle and Saar 2009): `f_out = (1 - n_s) f_collided + n_s f_opp(pre-collision)`. In a uniform field under a body force it is exactly a Brinkman drag `F = 2 n_s rho u` per cell and step (test `partial_bounce_back_is_a_brinkman_drag`). A topology optimisation density maps to it through `porosity_from_design(s, q) = q s / (q + 1 - s)` (`s` solid fraction), the convex interpolation of Borrvall and Petersson (2003) as used for LBM topology optimisation by Pingen, Evgrafov and Maute (2007); `s = 1` is a full solid voxel. | `Solver::set_porosity`, `porosity_from_design` |
| Forces, torques | Momentum exchange on every fluid-solid link, `F = -2 f*_opp(x) c_i` per link and step (Ladd 1994; Mei et al. 2002), plus the momentum the partial bounce-back removes on porous cells. Torque about `torque_center` with the link midpoint as lever. | `Pass::pull_edge`, `Solver::force` |
| Convergence | Relative L2 change of the velocity field between two checks, `|u - u_prev| / |u|`. | `Solver::relative_change` |
| Units | `dx`, `dt`, `rho` fix everything; `dt = Ma cs dx / U_ref` from a target Mach number (default 0.1), `tau = 3 nu dt / dx^2 + 1/2`. Conversions for velocity, viscosity, pressure, force, torque, body force, time; round trip tested. | `units.rs` |
| Temperature | Passive scalar on D3Q7 (`w0 = 1/4`, `cs^2 = 1/4`), BGK, `g_eq = w_i T (1 + 4 c_i.u)`, `kappa = (tau_g - 1/2) / 4`, advected by the flow's velocity, one-way coupled (forced convection). Fixed-temperature solids and faces by anti-bounce-back `g_i = -g*_opp + 2 w_i T_w`, adiabatic by bounce-back, outflow by zero gradient, volumetric source `+ w_i S`. Heat into the fluid counted per link. Above a cell Peclet number `max|u_a| / kappa` of 2 a non-equilibrium limiter (VF-49, 2026-11-29) keeps the collision from over-relaxing: `g' = g_eq + a (g_post - g_eq)` with the largest `a` in `[0, 1]` that keeps every population within `w_i (1 + 4 c_i.u) [T_lo, T_hi]`, the band of the equilibrium over the old temperatures of the cell and its six neighbours (fixed solids and faces at their temperature) and the cell's new one; `a = 1` (plain BGK, same bits) wherever the field is resolved. `Thermal::set_limiter(false)` turns it off. | `thermal.rs` |

## Validation

Tests: `cargo test --release -p viaform-fluid` (16 tests; 2 min 11 s on the loaded machine below, the cavity and cylinder tests take most of it). Table:
`cargo run --release -p viaform-fluid --example validate` (`quick` for a short run; `only=poiseuille,taylor,cavity,cylinder,sphere,determinism,perf`
selects sections, `cyl=20:0.05:i` and `sph=12:20` override the cylinder and sphere lists). The
full list takes hours on a loaded machine, so the numbers below come from section runs of that
example on 2026-11-22, on a machine shared with other builds (see Performance).

| Check | Reference | ViaForm | Error |
|---|---|---|---|
| Couette, H = 16, moving-wall bounce-back | linear profile | max error 3.3e-14 U | exact |
| Poiseuille (body force), BGK, tau 0.8, H = 16 / 32 / 64 | `u = g s (H - s) / (2 nu)` | L2 2.78e-3 / 6.95e-4 / 1.74e-4 | **order 2.000, 2.000** |
| same, regularized | same | L2 1.07e-3 / 2.67e-4 / 6.69e-5 | **order 2.000, 2.000** |
| Taylor-Green 2D decay, 128^2, BGK, tau 0.8 | `nu = (tau - 1/2) / 3` | nu x 0.99986 | -0.014 % |
| same, regularized, tau 0.8 | same | nu x 0.99981 | -0.019 % |
| same, regularized, tau 0.51 | same | nu x 1.00055 | +0.055 % |
| Partial bounce-back, uniform `n_s` 0.05 / 0.2 / 0.5 | `u = F / (2 n_s)`, drag = body force | same | < 1e-9 |
| Lid-driven cavity Re 100, 64^2 (23,000 steps) | Ghia et al. 1982, 15 u + 15 v centreline points | max 0.0078 U, rms 0.0038 U | **0.78 % of U** |
| same, 128^2 (42,000 steps) | same | max 0.0085 U, rms 0.0038 U | 0.85 % of U |
| Lid-driven cavity Re 400, 128^2 (92,000 steps) | same, without the misprinted point (note) | max 0.0053 U | **0.53 % of U** |
| Lid-driven cavity Re 1000, 128^2 (195,000 steps) | same | max 0.0151 U, rms 0.0079 U | 1.51 % of U |
| same, 256^2 (364,000 steps) | same | max 0.0175 U, rms 0.0076 U | 1.75 % of U |
| Schafer-Turek 2D-1 cD, D = 20 cells, peak inflow 0.1, halfway | 5.57 to 5.59 | 5.8758 | +5.1 % |
| same, interpolated bounce-back | 5.57 to 5.59 | 5.8082 | +3.9 % |
| same, interpolated, peak inflow 0.05 | 5.57 to 5.59 | 5.6578 | **+1.2 %** |
| same, cL | 0.0104 to 0.0110 | 0.0110 | in range |
| same, pressure difference front to back | 0.1172 to 0.1176 Pa | 0.1169 Pa | -0.3 % |
| same, interpolated, peak inflow 0.025 (177,500 steps) | cD 5.57 to 5.59 | **5.6234** | **+0.60 %** |
| same, cL | 0.0104 to 0.0110 | 0.0113 | +2.7 % |
| same, pressure difference | 0.1172 to 0.1176 Pa | 0.1163 Pa | -0.8 % |
| D = 10 cells, interpolated, peak inflow 0.02 (the test) | cD 5.57 to 5.59, cL 0.0104 to 0.0110, dp 0.1172 to 0.1176 | 5.7360, 0.0151, 0.1179 | +2.7 %, +37 %, +0.3 % |
| Sphere Re 20, D = 12 cells, interpolated, 12D x 8D x 8D slip box, u 0.05 (40,000 steps, residual not under 1e-6) | Schiller-Naumann cD 2.610 | 2.840 | +8.8 % |
| Conduction between plates (D3Q7) | linear | max error 4.0e-14 | exact |
| Uniform heat source between cold plates, H = 32 | parabola `S s (H - s) / (2 kappa)` | L2 1.0e-3, energy balance to 1e-6 | 0.10 % |
| Advection-diffusion of a sine wave, u 0.05 | `kappa`, phase speed `u` | kappa -0.92 %, speed +0.01 % | see Limits |
| Determinism, 48x32x32 block, LES, outlet, 300 steps | 1 thread vs 18 threads | hash 8ccfe907b6cec090 both | **bitwise equal** |

Notes.

- Poiseuille at fixed `tau` (diffusive scaling) converges at exactly second order: halfway
  bounce-back puts the wall half a cell out with a `tau`-dependent slip of order `dx^2`.
- Cavities are 2D: the x-z plane with one periodic cell in y, so the 3D code solves the 2D
  benchmark exactly. Ghia's data are themselves a 129^2 multigrid solution (about 1 % accurate
  at Re 1000), which is why refining to 256^2 does not lower the Re 1000 error further. At Re 400
  Ghia's `v = -0.23827` at `x = 0.9063` is a known misprint (its neighbours read -0.228 and
  -0.450, and every later study gives about -0.39 there); with it the max error reads 14.96 %.
- Cylinder: 2D the same way. Three effects, each measured: halfway bounce-back on a staircase
  circle (+1.2 % on cD against interpolated bounce-back at D = 20), compressibility (the peak
  inflow of 0.1 lattice, Mach 0.17, adds +2.6 % against 0.05; 0.02 against 0.05 changes cD by
  another 0.5 % at D = 10, and 0.025 against 0.05 another 0.6 % at D = 20, to +0.60 %), and the inlet shear fix in the method table (0.5 %). cL is a small
  difference of two large integrals and is noisy on coarse grids (+37 % at D = 10, in range at
  D = 20). The pressure is read in the first fluid cell in front of and behind the cylinder, half
  a cell off the surface points of the benchmark.
- Sphere: only the coarse case ran (each 3D case took 15 min on the loaded machine; the
  example also lists D = 16 at Re 20 and 100). +8.8 % is mostly set-up, not the solver: 12 cells
  per diameter, the sphere only 4 D from the inlet and 4 D from the slip sides (at Re 20 the
  viscous disturbance reaches far, and confinement raises drag by several percent), the run
  stopped at 40,000 steps before the 1e-6 residual, and Schiller-Naumann is itself a fit with
  about 5 % scatter against the measurements. A fair sphere check needs a 20 D box and D >= 24,
  which is a GPU-sized run (about 30 M cells).

### Absorbing layer (VF-49, 2026-11-30, `cargo test --release -p viaform-fluid --test sponge`)

| Test | Result |
| --- | --- |
| Plane sound pulse (Gaussian, 6 cells, amplitude 1e-3, right-moving) leaving a 400-cell line through a far-field face, `tau = 0.51`; reflected over incident peak at a probe 99 cells from the face | Bare face 0.968 (-0.3 dB, the pressure face reflects almost all of it, inverted). Density-only layer, 32 cells, strength 0.1: 0.311 (-10.2 dB). Layer with the filtered velocity target (32 cells, strength 0.1, filter 100 steps, the case default): 0.0706 (-23.0 dB), **22.7 dB below the bare face** (required 20). 16 cells: 0.186 (-14.6 dB); a 1000-step filter: 0.0247 (-32.2 dB). |
| 2D jet (8-cell force strip in a 0.01 co-flow, 64 cells wide, `tau = 0.53`) leaving through a far-field face 64 cells below the strip with a 16-cell layer, against a box 4 times longer with the same layer; centreline velocity averaged over the last 4000 of 16000 steps | Default layer (filter 100 steps, strength 0.1): +0.2 % at the layer's inner edge, **-1.7 % on the face** (required 10 %). Filter 400 steps: -3.6 % and -29.7 %; 2000 steps: -12.9 % and -45.1 % (the layer adds inertia `strength x filter steps` to slow changes and holds the developing jet back; the test asserts this is seen). Bare face and density-only layer: +0.9 %. |
| Steady uniform outflow through the layer | Unchanged to 1e-4 (the average starts from the flow and only follows it). |
| GPU against CPU (`tests/gpu.rs`, `gpu_absorbing_layer_matches_cpu`, Apple M5 Max): the 3D block of `gpu_matches_cpu_on_a_3d_block` with two pressure faces, one at density 1.002, an 8-cell layer and a 40-step filter, 400 steps | Max `|du| / umax` 3.1e-6, max `|drho|` 3.5e-8, force 2.8e-6 relative (f32 rounding); the layer itself changes the field by 0.43 `umax`. |

## Performance

`cargo run --release -p viaform-fluid --example validate only=perf` (100 steps at 128^3 after
3 warm-up steps; MLUPS = million cell updates per second). Apple M5 Max, 18 cores, 48 GB.

**These numbers are not a clean baseline.** Every run of 2026-11-22 shared the machine with
another agent's builds and benchmarks at a load average of 60 to 120 on 18 cores, so each
thread got a fraction of a core. They are lower bounds; rerun on a quiet machine and record the
baseline here (spec section 2, performance guard).

| Case | Threads | MLUPS (wall, loaded) |
|---|---|---|
| 128^3 periodic box, regularized | 1 | 5.6 |
| same | 18 | 17.4 |
| 128^3 sphere in a wind tunnel, regularized + LES, slip sides, outlet | 1 | 2.1 |
| same | 18 | 22.9 |

CPU time (unaffected by waiting for a core, still affected by cache and bandwidth contention):
the single-thread runs did 549 M cell updates in 75.3 s of user time, **7.3 MLUPS per core**,
about 137 ns per update. Memory: 2 x 19 f64 per cell plus 4 for the macroscopic field, 336 bytes
per cell, 716 MB resident at 128^3. Expected on a quiet machine: the step is bandwidth-light
(about 340 bytes per update), so it should scale close to linearly to 18 cores; the f32 GPU
port is the route to the 1 to 5 GLUPS class.

## JSON facade

`viaform_fluid::call(op, params) -> Result<Value, EngineError>`; errors carry a stable `code`
(`unknown_op`, `bad_params`, `bad_mask`, `bad_units`, `bad_grid`, `bad_boundary`,
`bad_parameter`, `too_large`, `unstable`, `diverged`) and a `message`.

| Op | Params | Returns |
|---|---|---|
| `version` | none | engine, version, lattices |
| `presets` | none | `air` and `water`: density, kinematic viscosity, thermal diffusivity, heat capacity |
| `units` | `voxel_mm`, `inlet_velocity`, `fluid`, `mach` | `dx_m`, `dt_s`, `u_lattice`, `tau`, `nu_lattice` |
| `run` | below | below |

`run` is a wind tunnel along +x: velocity inlet on the -x face, pressure outlet on +x, the four
other faces `sides`.

| Field | Meaning | Default |
|---|---|---|
| `domain_mm` | Box `[x, y, z]`, corner at the origin | required |
| `voxel_mm` | Voxel edge | required |
| `fluid` | `"air"`, `"water"` or `{density, viscosity, thermal_diffusivity?, heat_capacity?}` (SI) | air |
| `inlet_velocity` | m/s along +x | required |
| `mach` | Lattice Mach number of the inlet velocity (sets `dt`) | 0.1 |
| `obstacles` | Shapes in mm: `{"type": "box", "min", "max"}`, `{"type": "cylinder", "center", "axis", "radius", "length"?}`, `{"type": "sphere", "center", "radius"}`; a voxel is solid when its centre is inside | none |
| `mask` | 0/1 per voxel, index `(z * ny + y) * nx + x`, or-ed with the shapes | none |
| `solid_fraction` | 0..1 per voxel (a topology optimisation density); 1 is solid, below 1 becomes partial bounce-back through `porosity_from_design` with `interpolation_q` | none, q 0.1 |
| `sides` | `"slip"`, `"wall"` or `"periodic"` | slip |
| `collision` | `"regularized"` or `"bgk"` | regularized |
| `smagorinsky` | Constant, `null` for none, or omitted for auto (0.14 when `tau < 0.55`) | auto |
| `steps`, `tolerance`, `check_every` | Step cap; stop when the relative velocity change over `check_every` steps is under `tolerance` | 20000, 1e-4, 100 |
| `ramp_steps` | Inlet ramp from rest (sin^2); an impulsive start sends pressure waves the inlet and outlet reflect for tens of thousands of steps | one flow-through |
| `sponge_cells` | Outlet density sponge length (strength 0.1, density only) | `min(nx / 8, 24)` |
| `force_field` | Body force density per voxel, `[fx, fy, fz]` in N/m^3, cell index order (a fan or an actuator disk); Guo forcing per cell | none |
| `average_steps` | Forces averaged over this many final steps | `check_every` |
| `interpolated_walls` | Interpolated bounce-back on the shapes' exact surfaces | true |
| `torque_about_mm` | Torque reference point | solid centroid |
| `reference_length_mm` | Length for the Reynolds number | equivalent diameter of the frontal area |
| `thermal` | `{"inlet_c", "obstacle_c"}`: every obstacle held at `obstacle_c`, inflow at `inlet_c` | none |
| `field_stride` | Return velocity and pressure every `stride` voxels | none |
| `max_cells` | Guard | 20,000,000 |

Returns `grid`, `units` (`dx_m`, `dt_s`, `tau`, `u_lattice`, `smagorinsky`, `collision`),
`steps`, `converged`, `residual`, `time_s`, `reynolds`, `reference_length_mm`, `force_n`,
`drag_n` (x), `side_n` (y), `lift_n` (z), `torque_nm`, `frontal_area_mm2` (projected solid on
the y-z plane), `cd` and `cl` (on that area and `0.5 rho U^2`), `pressure_drop_pa` (mean inlet
plane minus mean outlet plane), `max_velocity_ms`, `solid_voxels`; with `thermal`, `heat_w`
(from the obstacles into the fluid), `max_fluid_c`, `outlet_mean_c`; with `field_stride`,
`fields` (`dims`, `stride`, `spacing_mm`, `velocity_ms` as `[u, v, w]` per sample and
`pressure_pa`, x fastest).

Example (from `tests/facade.rs`): a 4 mm cube held at 40 C in a 40 x 16 x 16 mm air channel at
0.5 m/s, 0.5 mm voxels, 6000 steps: cD 1.55, 0.078 W into the air, outlet mean 20.61 C (the
outlet enthalpy rise, 1.28e-4 m3/s x 1210 J/(m3 K) x 0.61 K, is 0.095 W; a Whitaker-type
correlation gives about 0.09 W).

## Limits and next steps

- Staircase walls: voxel masks and topology optimisation densities have no sub-voxel surface, so
  they use halfway bounce-back (effective shape off by up to half a voxel, drag first order in
  the voxel size). Shape primitives use interpolated bounce-back. A smoothed density could give
  link distances from its 0.5 level set (not done).
- Compressibility: LBM is weakly compressible; errors grow with the Mach number squared. On the
  Schafer-Turek cylinder a peak inflow of 0.1 (lattice) adds about +2.5 % to cD against 0.02.
  The facade's default Mach 0.1 refers to the mean inlet speed; use 0.05 where 1 % matters.
- High Reynolds numbers: the regularized operator with Smagorinsky runs down to `tau - 1/2` of
  1e-3 to 1e-2; propeller tips at full speed need more (cumulant or recursive regularized
  collision, wall models) and far finer voxels than a CPU affords.
- Rotors: no rotating geometry yet. Actuator disk done (2026-11-28): a rotor's radial thrust
  and torque per unit span (from BEMT) are spread with a 1.5-cell Gaussian as a per-cell force
  field (`Solver::set_force_field`) on a disk one cell thick, and the slipstream is compared with
  momentum theory (far-wake velocity, contraction, disk inflow, momentum balance):
  `cargo run --release -p viaform-fluid --example actuator_disk [results.json]`, results for
  the prop5 design in `docs/generative/prop5/cfd.json` and `cfd.md`. It checks the induced flow,
  not blade aerodynamics, tip vortices or noise, and runs at a lattice Reynolds number of a few
  hundred. Next: actuator lines (per-blade forces rotating with the rotor), then sliding or
  immersed-boundary rotors.
- Topology optimisation: the porosity field is ready; the adjoint LBM (Pingen et al. 2007,
  Krause et al. 2013) and the coupling to the generative engine's optimiser are not written.
- GPU: the pass is local and branch-light; port to a wgpu compute shader in f32 (spec E-4, E-11).
- Temperature is one-way (no buoyancy) and D3Q7 BGK has a numerical diffusivity deficit of
  `(tau_g - 1/2) u^2` (0.9 % at u = 0.05 in `advection_diffusion_of_a_wave`).
- High cell Peclet numbers (VF-49, 2026-11-29, `cargo test --release -p viaform-fluid --test
  thermal`). Plain BGK over-relaxes near `tau_g = 1/2`: a step entering through an inlet face
  at u = 0.05 undershoots to -6.2 % and overshoots +3.8 % at cell Peclet 50 (-9.8 % / +4.7 % at
  100, -17 % / +5.2 % at 200), and next to the corners of a block held at 1 in a stream at 0
  the fluid reaches -36 % and 109 % at Peclet 100. With the limiter: no undershoot or overshoot
  above 1e-16 in both tests at Peclet 50 to 200, and the inlet front is closer to the analytic
  `erfc` profile than BGK's at 100 and 200 (L1 over the cells 0.60, 0.73, 1.13 against BGK's
  0.49, 0.87, 1.39). Conduction, source and wave tests (all at cell Peclet 2 or below) are
  unchanged bit for bit. Rejected: TRT with the magic parameter 1/4 is free of undershoot too
  but, with `tau_g - 1/2` of a few thousandths, puts `tau_+` above 100 so the rest and
  transverse populations (three quarters of the D3Q7 weight) barely relax: the front smears to
  27, 53 and 101 cells (10 % to 90 %) at Peclet 50, 100, 200 against 8, 6 and 4 analytic. TRT
  with `Lambda = 1/12` diverges there, and `tau_+ = 1` (regularized) diverges from Peclet 100.
  Under-resolved fronts stay under-resolved: at cell Peclet 100 and above the limiter clips
  rather than resolves them, so the facade's `thermal_peclet` warning still has a point (a
  sharp front is about 2 cells wide, not oscillating).

## References

- P. L. Bhatnagar, E. P. Gross, M. Krook, A model for collision processes in gases, Phys. Rev. 94 (1954) 511-525.
- Y. H. Qian, D. d'Humieres, P. Lallemand, Lattice BGK models for Navier-Stokes equation, Europhys. Lett. 17 (1992) 479-484.
- J. Latt, B. Chopard, Lattice Boltzmann method with regularized pre-collision distribution functions, Math. Comput. Simul. 72 (2006) 165-168.
- S. Hou, J. Sterling, S. Chen, G. D. Doolen, A lattice Boltzmann subgrid model for high Reynolds number flows, Fields Inst. Commun. 6 (1996) 151-166.
- Z. Guo, C. Zheng, B. Shi, Discrete lattice effects on the forcing term in the lattice Boltzmann method, Phys. Rev. E 65 (2002) 046308.
- A. J. C. Ladd, Numerical simulations of particulate suspensions via a discretized Boltzmann equation, J. Fluid Mech. 271 (1994) 285-339.
- R. Mei, D. Yu, W. Shyy, L.-S. Luo, Force evaluation in the lattice Boltzmann method involving curved geometry, Phys. Rev. E 65 (2002) 041203.
- T. Kruger, H. Kusumaatmaja, A. Kuzmin, O. Shardt, G. Silva, E. M. Viggen, The Lattice Boltzmann Method: Principles and Practice, Springer (2017), sections 5.3 (velocity and pressure boundaries) and 8 (forcing).
- S. D. C. Walsh, H. Burwinkle, M. O. Saar, A new partial-bounceback lattice-Boltzmann method for fluid flow through heterogeneous media, Comput. Geosci. 35 (2009) 1186-1193.
- T. Borrvall, J. Petersson, Topology optimization of fluids in Stokes flow, Int. J. Numer. Meth. Fluids 41 (2003) 77-107.
- G. Pingen, A. Evgrafov, K. Maute, Topology optimization of flow domains using the lattice Boltzmann method, Struct. Multidisc. Optim. 34 (2007) 507-524.
- U. Ghia, K. N. Ghia, C. T. Shin, High-Re solutions for incompressible flow using the Navier-Stokes equations and a multigrid method, J. Comput. Phys. 48 (1982) 387-411.
- M. Schafer, S. Turek, Benchmark computations of laminar flow around a cylinder, in Flow Simulation with High-Performance Computers II, Notes Numer. Fluid Mech. 52 (1996) 547-566.
- L. Schiller, A. Naumann, Uber die grundlegenden Berechnungen bei der Schwerkraftaufbereitung, Z. Ver. Dtsch. Ing. 77 (1933) 318-320.
- M. Bouzidi, M. Firdaouss, P. Lallemand, Momentum transfer of a Boltzmann-lattice fluid with boundaries, Phys. Fluids 13 (2001) 3452-3459.
- H. Xu, P. Sagaut, Analysis of the absorbing layers for the weakly-compressible lattice Boltzmann methods, J. Comput. Phys. 245 (2013) 14-42.
- E. Akervik, L. Brandt, D. S. Henningson, J. Hoepffner, O. Marxen, P. Schlatter, Steady solutions of the Navier-Stokes equations by selective frequency damping, Phys. Fluids 18 (2006) 068102.
- A. Mani, Analysis and optimization of numerical sponge layers as a nonreflective boundary treatment, J. Comput. Phys. 231 (2012) 704-716.

## Mesh geometry (VF-49)

Code: `fluid/src/mesh.rs`, `Shape::Mesh` in `fluid/src/geometry.rs`, tests in
`fluid/tests/mesh.rs` (`cargo test --release -p viaform-fluid --test mesh`; the sphere drag
comparison is `-- --ignored`).

| Piece | What it does |
|---|---|
| Input | Binary and ASCII STL (`Mesh::from_stl_bytes`, `Mesh::from_stl_path`; a binary file is recognised by its exact size even when its header starts with `solid`), or vertices and triangles (`Mesh::from_indexed`). Vertices closer than 1e-9 of the bounding box diagonal are welded (hash grid), degenerate triangles dropped, and the whole mesh flipped when its signed volume is negative. `Mesh::triangles()` keeps the input order (STL file order or `from_indexed` order, minus the degenerate triangles), so a mesh saved (inline JSON or `to_binary_stl`) and loaded again has the same vertex and triangle lists (VF-49, 2026-11-29; before, the list came out in BVH order, which a reload permuted again, and the case hash had to sort the triangles). `Mesh::edge_report` counts boundary and non-manifold edges (`watertight()`). |
| BVH | Median split on the widest centroid axis, 4 triangles per leaf, a second copy of the triangles stored in leaf order for the tree walks, the voxeliser, the volume and the area (the same order as before, so every mask, distance and sum is unchanged to the bit). Each node also keeps its vector area, area-weighted centroid and radius for the far-field winding number. |
| Ray hit | Closest hit through the BVH, Moller-Trumbore on both sides, barycentric bounds widened by 1e-12 so a ray through a shared edge cannot slip between the two triangles. `geometry::wall_distance` and `mesh::wall_distance` give the Bouzidi `q` exactly as for the primitives. |
| Inside test | Generalised winding number (Jacobson et al. 2013), solid when at least 1/2: the exact sum of triangle solid angles (Van Oosterom and Strackee 1983) below 256 triangles, above that the first-order dipole of each BVH cluster farther than 3 radii (Barill et al. 2018) and exact sums nearer. About 1 % off deep inside a sphere, exact near the surface, which is all the 1/2 threshold needs. Used by `Shape::contains` and `Mesh::contains`. |
| Transform | `world = R (scale * local) + translation`, `R` a unit quaternion. JSON `{"rotation": [w, x, y, z]}` or `{"axis": [..], "angle_deg": ..}`, plus `translation`, `scale`, all optional. `apply`, `inverse_apply`, `inverse`, `then_after` (composition). |
| Voxelisation | `Mesh::voxelize_transformed(&tf, dims, h, origin) -> Vec<bool>` and `Mesh::voxelize_into` (ORs into an existing mask), same cell-centre rule and index order as `geometry::voxelize`. Choice: signed ray crossings along x rows rather than a winding number per cell, because a row costs one sort of a few crossings while the per-cell winding number costs a tree walk per cell. Vertices are transformed once, triangles binned by the rows their yz box covers (CSR), each row tests its triangles with exact canonical edge functions and a symbolic perturbation of the line for ties (a line through a shared edge or vertex counts exactly once), sorts the crossings and sweeps the cells (solid when the running count is at least 1, so overlapping shells union). A row whose count does not return to zero went through a gap; only that row falls back to the winding number per cell. Rayon over z planes; cells outside the transformed bounding box are never touched. |
| Shape | `Shape::Mesh { mesh: MeshRef, transform }`. `MeshRef` holds an `Arc<Mesh>`; JSON `"mesh": {"path": "file.stl"}` (relative to the process working directory), `{"stl_ascii": "..."}` or `{"vertices": [...], "triangles": [...]}`. A mesh from a file serialises back as its path. Primitive shapes keep their per-cell code path (bit-identical masks and distances). |

Validation (2026-11-29, loaded machine):

| Check | Result |
|---|---|
| Icosphere, 20,480 triangles, r = 11.3 cells, against `Shape::Sphere` | masks identical (6,038 solid cells, 0 differ; allowed band: the 0.0032-cell sagitta); per-cell winding test equals the row voxeliser on every cell; 9,200 links, every mesh `q` between the sphere's and the sphere shrunk by the sagitta along the same ray, mean abs difference 3.1e-3, none missed |
| Cylinder, 192 segments, axis (0.3, -0.5, 0.8) through a transform, against `Shape::Cylinder` | masks identical (3,314 cells); 7,046 links, every hit on the cap or within the sagitta (0.001 cell) of the side |
| Winding number, 5,120-triangle sphere | exact sum within 1e-9 of 1 and 0, BVH approximation within 0.9 %; with 10 triangles removed (boundary edges) points inside stay inside and the voxelised mask equals the closed sphere's (0 of 19,400 cells differ) |
| Transform | apply then inverse to 1e-12; a transformed mesh voxelises like the mesh built from transformed vertices; JSON axis-angle round trip |
| prop5.stl (46,584 triangles, 23,292 vertices, watertight, bbox +-65.87 x +-65.85 x +-3.0 mm, signed volume 3,502.8 mm^3) | 200^3 cells over the bbox (h 0.685 mm): 3,442.7 mm^3 (-1.72 %, blades under 3 mm thick), rotated 0.37 rad -2.34 %; at h 0.2 mm (663 x 663 x 34): 3,501.9 mm^3 (-0.03 %); spot check of 8,025 cells against the winding number, 0 differ |
| Reload (`reload_keeps_the_triangle_order`) | 1,280-triangle icosphere, triangles shuffled and inward: loading flips them in place and keeps their order; inline JSON reload gives identical vertices, triangles and JSON text; STL written then read twice gives identical lists; inside tests and winding numbers equal to the bit |
| Speed | prop5 on 200^3 in 2 to 44 ms; an 81,920-triangle sphere filling 200^3 (every row crosses it) in 28 ms, volume within 0.006 % |
| Sphere drag, D = 10 cells, Re 20, u 0.05, 12D x 8D x 8D slip box, 6,200 steps (`--ignored`) | icosphere (20,480 triangles) cD 2.8719 against primitive cD 2.8725: -0.023 %, identical masks (709 s for both runs on the loaded machine) |

Limits: orientation is fixed globally (by the sign of the total volume), not per shell, so a
file mixing inward and outward shells needs repair first; the far-field winding number is first
order; the row voxeliser assumes the leak rows are few (a mesh full of holes falls back to the
per-cell winding number everywhere, still correct but slower); the uniform scale only (no
shear or per-axis scale).

References: A. Jacobson, L. Kavan, O. Sorkine-Hornung, Robust inside-outside segmentation using
generalized winding numbers, ACM Trans. Graph. 32 (2013) 33. G. Barill, N. Dickson, R. Schmidt,
D. I. W. Levin, A. Jacobson, Fast winding numbers for soups and clouds, ACM Trans. Graph. 37
(2018) 43. T. Moller, B. Trumbore, Fast, minimum storage ray-triangle intersection, J. Graph.
Tools 2 (1997) 21-28. A. Van Oosterom, J. Strackee, The solid angle of a plane triangle, IEEE
Trans. Biomed. Eng. 30 (1983) 125-126.

## GPU backend (VF-49)

`fluid/src/gpu/` (`viaform_fluid::gpu`, feature `gpu`): `GpuSolver`, the same step as `Solver`
in a wgpu 30 compute shader (Metal on Apple). The CPU f64 solver stays the reference.

| Piece | Choice | Code |
|---|---|---|
| Physics | Everything the CPU step does: D3Q19, BGK and regularized collision, Smagorinsky LES per cell, Guo forcing (uniform and per cell), halfway and Bouzidi bounce-back, moving wall and velocity inlet (uniform, parabolic at the link crossing), pressure outlet, free slip, periodic, face priorities on edges and corners, partial bounce-back, absorbing layer (density and filtered velocity target, the average in a per-cell vec4 buffer). One kernel, a line-by-line port of `Pass::plane`. | `step.wgsl` |
| Precision | f32 populations stored shifted, `h_q = f_q - w_q`, density carried as `rho - 1`. Raw f32 spends the mantissa on the constant `w_q` (up to 1/3) and leaves 3 to 5 digits for the deviations that carry the flow; shifted, the deviations keep all 24 bits. All boundary rules are rewritten in `h` (anti-bounce-back and the momentum exchange get their constant `2 w_q` terms written out). Host sums (force, torque, convergence) in f64. | `step.wgsl`, `mod.rs` |
| Layout, scheme | Structure of arrays, index `q * cells + cell`, so consecutive threads read consecutive addresses. Pull with two buffers, as the CPU. The AA pattern would halve the population memory but stores even and odd steps differently, which doubles the Bouzidi and slip code and breaks CPU and GPU hand-over between arbitrary steps; two buffers fit up to about 150 M cells in 48 GB. 172 bytes moved per update (2 x 76 populations, 16 macroscopic, 4 cell info). | `mod.rs` |
| Boundary data | One `u32` per cell: kind (bulk, edge, solid) and a boundary slot for fluid cells with a solid neighbour or a porosity. A slot holds 19 wall distances (0.5 is halfway) and receives the cell's force and torque each step. Interior bulk cells take a fixed-offset gather; others wrap. | `GpuSolver::rebuild` |
| Forces | Momentum exchange per slot in the step kernel, then a GPU tree reduction (256 slots per workgroup); partials added on the host in f64 in workgroup order, so repeated runs are bitwise equal (tested). `relative_change` the same way over the cells. | `reduce.wgsl` |
| API | `GpuContext::new` (one device shared by solvers), `GpuSolver::new`, `with_context`, `from_solver` (copies config, mask, force field, torque centre, populations and macroscopic field of a CPU solver), the CPU set-up calls (`set_solid`, `set_solid_mask`, `set_wall_distance` with the same link rule and clamping, `set_links`, `set_porosity`, `set_force_field`, `set_body_force`, `set_face`, `set_sponge`, `init`, `torque_center`), `step`, `run` (64 steps per command buffer, no wait), `run_to_steady`, `relative_change`, `force`, `torque`, `macroscopic` (readback on demand), `upload_populations` and `download_populations` in the CPU layout, `sync`. | `mod.rs` |
| Moving bodies | The CPU's method on the device: host re-voxelization each step, deltas uploaded, refill and moving-wall rule and per-body loads in kernels. See "Moving bodies on the GPU" below. | `bodies.rs`, `bodies.wgsl`, `step.wgsl` |

Validation, `cargo test --release -p viaform-fluid --features gpu --test gpu -- --nocapture`
(13 tests with the moving-body ones below, about 3 minutes on the loaded machine), 2026-11-29,
Apple M5 Max:

| Check | CPU (f64) | GPU (f32) |
|---|---|---|
| CPU vs GPU, 40 x 24 x 18 block, regularized + LES, body force, inlet, outlet + sponge, slip, moving wall, periodic z, Bouzidi sphere, porous slab, 400 steps | reference | max `|du|` 9.2e-6 of `u_max`, max `|drho|` 5.5e-7, force 3.2e-6 and torque 4.8e-6 relative, populations within 2.9e-7 |
| same, BGK, per-cell force field, parabolic inlet | reference | 7.4e-6, 1.1e-7, 2.1e-6, 6.8e-6 |
| Hand-over: CPU state onto a new GPU solver, 50 more steps on both | reference | max `|du|` 3.1e-6 of `u_max` |
| Poiseuille, BGK, H = 8 / 16 / 32, u 0.01 | L2 1.112e-2 / 2.781e-3 / 6.95e-4 | 1.113e-2 / 2.799e-3 / 7.69e-4, orders **1.991**, 1.864 |
| same, regularized | 4.279e-3 / 1.070e-3 / 2.67e-4 | 4.282e-3 / 1.088e-3 / 3.39e-4, orders **1.977**, 1.683 |
| Taylor-Green 64^2, viscosity error, BGK 0.8 / reg 0.8 / reg 0.56 | | +0.020 % / +0.001 % / -0.033 % |
| Lid-driven cavity Re 100, 64^2 vs Ghia | max 0.0078 U, rms 0.0038 U | max **0.0078 U**, rms 0.0038 U (18,000 steps) |
| Schafer-Turek 2D-1, D = 10, interpolated, peak inflow 0.02 | cD 5.7360 | cD **5.7359** (-0.002 %), cL 0.0150, dp 0.1179 |
| Two identical GPU runs, periodic box with LES | | bitwise equal |

Notes on f32.

- Transients agree with the CPU to 1e-5 of the velocity scale after hundreds of steps, which is
  round-off, not a different scheme.
- Steady states stagnate: the iteration stops once the slowest mode's correction per step
  (decay rate times remaining error) falls under half an ulp, so the f32 fixed point sits about
  `ulp / (2 rate)` from the f64 one. Poiseuille GPU vs CPU L2: 1.5e-6, 1.9e-5, 8e-5 at H = 8, 16,
  32, times 4 per doubling (the rate goes as `nu / H^2`). That is why the order falls to 1.7 to
  1.9 between 16 and 32 while 8 to 16 is second order: at H = 32 the f32 floor is a quarter of
  the discretisation error. Flows that converge by convection (cavity, cylinder) are not
  affected at the 1e-4 level: cD matches the CPU to 2e-5. Purely diffusive steady problems on
  fine grids need the CPU (or a later f64 or compensated kernel).
- The velocity change between convergence checks levels off at a few 1e-7 in f32, so
  `run_to_steady` on the GPU uses a tolerance of 1e-6 where the CPU uses 1e-7.

Performance, `cargo run --release -p viaform-fluid --features gpu --example gpu_bench`
(300 steps at 128^3, 100 at 256^3 on the GPU after 10 warm-up steps; 20 and 5 steps on the CPU,
18 threads). Measured 2026-11-29 09:45 with `uptime` load averages of 690 to 700 on 18 cores
(other sessions' builds), so the CPU column is far below its quiet-machine value and the GPU
column is shared with whatever else ran on the GPU; repeated GPU runs spread by about 15 %.

| Case | Cells | CPU MLUPS | GPU MLUPS | GPU / CPU |
|---|---|---|---|---|
| Periodic box, regularized | 128^3 | 15.6 | 1818 | 116x |
| Sphere tunnel, regularized + LES, Bouzidi, slip, inlet, outlet + sponge | 128^3 | 15.8 | 1250 | 79x |
| Periodic box, regularized | 256^3 | 20.1 | 1394 | 69x |
| Sphere tunnel, same | 256^3 | 19.3 | 1054 | 55x |

At 1.8 GLUPS the step moves about 310 GB/s; the M5 Max's memory bandwidth leaves room for
roughly a factor 1.5 to 2 (fewer bytes per update with the AA pattern or f16 storage, a 3D
dispatch without index divisions). Memory: 172 bytes per cell plus 32 per boundary slot, 2.9 GB
at 256^3.

Limits: no thermal D3Q7 on the GPU, the CPU solver does not expose its porosity, wall distances
and sponge (so `from_solver` cannot copy them). The hand-over works CPU to GPU only (moving
bodies included). `Solver::set_populations` now takes what `download_populations` returns, but
the CPU solver has no setter for its macroscopic field (read by pressure faces, moving walls
and the refill in the first step) or its step count (body poses, ramps), so a GPU to CPU
hand-over is not added yet. The facade does not use the GPU yet.

### Moving bodies on the GPU

`GpuSolver::add_body(Body)` (any `BodyGeometry`, as on the CPU) and
`GpuSolver::add_mesh_body(&MeshBody)` (a mesh, its placement, motion and grid map;
`MeshBody::body()` gives the identical CPU body), then `body_load`, `body_loads`,
`body_axis_torque`, `body_state`, `set_body_motion`, `is_solid`, `fluid_momentum`, and
`run_with_loads(n)`, which returns the loads of every body at every step and reads them back
once. `from_solver` copies a CPU solver's bodies at the pose of its last step. Same method,
same order of operations, same results as the CPU (see "Moving bodies" below), in f32.

Design choice: the host re-voxelizes, the device does everything that touches populations.

| Step | Where | What moves between host and device |
|---|---|---|
| Pose at `n + 1/2`, sweep box, inside test of every cell in it through the inverse pose | host, rayon; mesh bodies by `Mesh::voxelize_into` (row voxeliser) on the sweep box, other geometries by `contains` per cell | nothing |
| New owners, covered and uncovered cells, kinds of the changed cells and their neighbours | host (`bodies.rs`, the CPU's `update_bodies` line by line) | scatter list `(cell, info word, moving slot)` of the cells whose words changed, 16 bytes each |
| Moving links: every fluid edge cell next to a body cell, wall distance from the body's ray hit (mesh bodies: the same BVH ray hit bounded at `t <= 1`, the same value, which took the link time at 128^3 from 27 to 16 ms wall), sorted by `(cell, q)` | host | per link `(q, body)` 8 bytes, per cell with links `(first link, direction mask)` 8 bytes |
| Momentum of covered cells, refill of uncovered ones (equilibrium at the body velocity at the cell, `w`-weighted mean density of the neighbours that were fluid, plus by default the non-equilibrium part of `j1` and `j2`; the host sends the neighbour mask and the two cells) | device, `covered` and `refill` in `bodies.wgsl` | per covered cell 16 bytes, per refilled cell 48 bytes |
| Moving-wall Bouzidi on body links, wall velocity `v + omega x r` and lever arm `r` at the wall point computed per link from the body's pose (48 bytes per body), nearest periodic image | device, `moving_link` in `step.wgsl` | nothing |
| Per-link loads (GI force and torque, plain exchange force and torque), covered and refilled momentum | device, written per entry, reduced per body (256 entries per workgroup) | partials per workgroup and body, summed in f64 on the host in workgroup order |

The host never reads populations during a run, so it prepares step `n + 1` while the device runs
step `n` (three steps in flight at most). A full mask upload would be 4 bytes per cell (67 MB at
256^3); the deltas are 130 kB per step at 128^3 and 560 kB at 256^3 for prop5. A cell a body
covers keeps its static slot (zero loads while covered), so static solids and bodies mix; the
step kernel reads the body buffers only on a link into a body cell (kind 3), so a solver
without bodies runs the static step unchanged.

That was the host update (`BodyUpdate::Host`). Since 2026-11-29 mesh bodies are updated on the
device by default (`BodyUpdate::Device`, next subsection), because on the loaded machine the host
update bounded every propeller run.

Validation (`tests/gpu.rs`, 2026-11-29, same machine; CPU figures from `tests/motion.rs`):

| Check | CPU (f64) | GPU (f32) |
|---|---|---|
| Taylor-Couette, R2 = 8 / 16 / 32, tau 0.8, uw 0.01, same steps as the CPU to 1e-10 | profile L2 5.3e-3 / 1.9e-3 / 3.2e-4, torque x 0.99997 / 1.0021 / 1.0004 | profile L2 5.34e-3 / 1.89e-3 / 3.17e-4, torque x 0.99998 / 1.00211 / 1.00038; GPU vs CPU profile 1.5e-7 / 1.1e-6 / 4.2e-6, torque 5.8e-6 / 1.1e-6 / 8.4e-6 |
| Galilean check, D = 10 cylinder moving at 0.02 against fixed in a -0.02 stream, 3000 steps | `force` -0.12 %, worst window 0.32 %, scatter 24 %; `exchange_force` +0.015 %, 0.32 %, 174 % | `force` -0.125 %, worst window 0.33 %, scatter 23.8 %; `exchange_force` +0.011 %, 0.32 %, 174 % |
| Momentum balance, sphere moving and spinning in a periodic box, 1200 steps, 2161 covered, 2171 refilled | `exchange_force` residual 1.1e-11 of the change, `force` 0.40 % | `exchange_force` residual 8.1e-6 of the change (f32 round-off of the populations and loads), `force` 0.40 % |
| Body at rest against a static solid with the same Bouzidi distances, 300 steps | bit for bit | populations bit for bit (the wall term is a separate addition, so the shader compiler cannot fuse it into the static expressions), force 6.7e-5 relative (summed in another order) |
| Two moving bodies (spinning, drifting box; sphere crossing the periodic z faces), static solid, LES, inlet, outlet, 120 steps, GPU vs CPU | reference | masks equal, max `|du|` 1.3e-6 of `u_max`, max `|drho|` 2.6e-7, body force sums over the last 60 steps 1.7e-6 relative, static force 5.2e-6; two GPU runs bitwise equal (populations and per-step loads) |
| Hand-over, the same case 60 steps on the CPU, then 60 more on both | reference | max `|du|` 1.4e-6 of `u_max`, max `|drho|` 1.8e-7, body 0 force 1.0e-5 relative |
| prop5 spinning, 96 x 96 x 24 periodic, 77 cells across (h 1.71 mm), tip speed 0.04 after a 100-step ramp, regularized + LES, 300 steps, mean of steps 150 to 300 | thrust 5.0798e-2, axis torque -7.8535 | generic path: thrust 1.5e-6 and torque 2.0e-6 relative, worst step thrust 1.6e-4 of the mean, masks equal; mesh path (row voxeliser): masks equal, same loads |

Performance, `gpu_bench` (prop5 0.6 of a periodic box across, tip speed 0.04, regularized + LES;
`/usr/bin/time` per variant, `uptime` load 950 to 980 on 18 cores during the runs):

| prop5, GPU | Cells | MLUPS | host wall ms / step (all, inside tests, links) | host CPU ms / step | links | changed cells | kB / step |
|---|---|---|---|---|---|---|---|
| no body | 128^3 | 1596 | | | | | |
| mesh path | 128^3 | 67 | 31.0, 14.4, 15.9 | 8.5 | 7,640 | 2,832 | 129 |
| generic path (winding number per cell) | 128^3 | 48 | 43.3, 26.2, 16.5 | 44 | 7,640 | 2,832 | 129 |
| no body | 256^3 | 1655 | | | | | |
| mesh path | 256^3 | 293 | 56.4, 20.5, 33.2 | 36 | 38,360 | 10,508 | 562 |
| generic path | 256^3 | 130 | 126.8, 83.7, 40.6 | 270 | 38,496 | 10,604 | 560 |

Limits of the GPU bodies: the host update bounds the step rate when the CPU is busy (above); the
mesh path's row voxeliser and the CPU's winding number agree on prop5 cell for cell but can differ
on ties on the surface or on a leaky mesh; `from_solver` takes mesh bodies over on the generic
path; bodies are prescribed (one-way), as on the CPU.

## Moving bodies (VF-49)

Prescribed rigid motion of any geometry, two-way in the sense of loads (forces and torques on
each body), one-way in motion (the motion is given, not integrated from the loads). Code:
`fluid/src/motion.rs` (motion, poses, body abstraction) and the moving-body part of
`fluid/src/solver.rs` (`Solver::add_body`, `update_bodies`, `Pass::moving_link`). Tests:
`fluid/tests/motion.rs`.

### API

All in lattice units: positions in cells (cell `(i, j, k)` centred on the integer point),
time in steps, velocities in cells per step, angular velocities in radians per step.

| Item | What it is |
|---|---|
| `motion::BodyGeometry` | Trait: `contains(p)` and an optional `ray_hit(p, d)` (first `t >= 0` where `p + t d` meets the surface). Implemented for `Shape` (so the mesh variant comes for free), `Vec<Shape>` (union) and `InsideFn` (inside test only, staircase walls). |
| `motion::Body` | Geometry plus `Motion`. `Body::new` takes lattice coordinates; `on_grid(h, origin)` maps a geometry in its own units (the `voxelize` convention); `with_bounds(min, max)` sets the bounding box that limits the sweep (`Body::shapes` takes it from bounded primitives; without one the whole domain is swept every step). |
| `motion::Motion` | `Fixed`; `Steady { center, axis, omega, velocity, ramp }` (constant rotation about an axis through `center` plus constant translation, with a smoothstep spin-up over `ramp` steps); `Schedule { center, axis, samples }` (angle and displacement samples, cubic Hermite with Catmull-Rom tangents, so pose and velocity are continuous; linear continuation outside the samples; `Motion::from_rates` integrates an rpm log); `Function` (any `t -> RigidState`). Serde for all but `Function`. |
| `motion::RigidState` | Pose at an instant: `x = R (b - c) + p`; `to_world`, `to_body`, `velocity_at(x) = v + omega x (x - p)`. |
| `Solver::add_body(body) -> index` | Voxelizes at once, no momentum accounting for the fluid it displaces. |
| `Solver::body_load(i) -> BodyLoad` | Last step: `force`, `torque` (about the body's motion centre), `exchange_force`, `exchange_torque`, `covered`, `refilled`. `body_axis_torque(i)` is the torque about the body's own axis. |
| `Solver::body_state`, `set_body_motion`, `is_solid`, `fluid_momentum` | Pose used by the last step, motion change, effective solid mask, total fluid momentum. |

`Solver::force()` and `torque()` keep covering static solids and porous cells only; bodies
report through `body_load`.

### Method

Each step `n`, before the stream-collide pass, every body is moved to its pose at the
mid-step time `n + 1/2`:

1. Sweep box: the body's bounding box transformed by the pose, plus two cells, clamped on
   walled axes; on periodic axes it may cross the faces (cells are addressed in unwrapped
   coordinates, so a body moves continuously through a periodic box). Where box plus margins
   reach a full period, the window is one period placed on the cell centres inside the box
   (centred on them), not starting at the lower margin: until 2026-11-29 a body on a thin
   periodic axis (a 2D case one cell thick) or exactly as long as a periodic box was tested
   two or more cells below its geometry and never voxelized unless its geometry was unbounded
   along that axis (tests `body_on_a_thin_periodic_axis_is_voxelized`,
   `body_spanning_a_periodic_axis_is_voxelized`; the facade's whole-grid sweep workaround is
   gone).
2. Re-voxelization: every cell centre in the sweep box is mapped through the inverse pose and
   tested with `contains` (rayon over cells, collected in order). Cell owners are rebuilt
   (lowest body index wins an overlap; static solids keep their cells).
3. Covered cells (fluid to body): their populations leave the fluid; their momentum
   `sum c_i f_i` goes into the exchange load.
4. Uncovered cells (body to fluid) are refilled (`Solver::set_refill`, default
   `Refill::NonEquilibrium` since 2026-11-29) with the equilibrium at the body's velocity at
   the cell `u_w` and the `w_i`-weighted mean density `rho` of the neighbours that were already
   fluid (Lallemand and Luo 2003 use the wall velocity the same way), plus the non-equilibrium
   part extrapolated along the link closest to the wall normal (Caiazzo 2008; Fillion et al.
   use the same equilibrium plus non-equilibrium split). The discrete normal is
   `n = -sum_i w_i c_i [x + c_i solid]`; the link `c_k` maximises `c_k.n / |c_k|` among the
   neighbours that were fluid; with `g(y) = f*(y) - f_eq(rho(y), u(y))` the post-collision
   non-equilibrium of a cell (populations of the current buffer, macroscopic values of the last
   step), `f_i = f_eq,i(rho, u_w) + 2 g_i(x + c_k) - g_i(x + 2 c_k)` when `x + 2 c_k` was fluid
   too, `f_eq,i(rho, u_w) + g_i(x + c_k)` otherwise, `f_eq,i(rho, u_w)` without any fluid
   neighbour. `Refill::Equilibrium` is the earlier scheme (equilibrium only), bit for bit. The
   refilled momentum is taken out of the exchange load either way.
5. Cell kinds (bulk, edge, solid) are recomputed only for the changed cells and their 18
   neighbours, so the bulk fast path stays valid.
6. Moving links: for every link from a fluid cell into a body cell, the wall fraction `q` from
   the body's `ray_hit` in the body frame (halfway when it has none), the wall point
   `x_w = x - q c_i`, the wall velocity `u_w = v + omega x (x_w - p)` there and the lever arm
   `x_w - p`. Links are sorted by `(cell, direction)` and looked up by binary search on edge
   cells only.

In the pass, a link into a body uses Bouzidi's linear interpolated bounce-back with the moving
wall term (Bouzidi, Firdaouss and Lallemand 2001; Ladd 1994):
`q < 1/2`: `f_i = 2q f*_opp(x) + (1 - 2q) f*_opp(x + c_i) + 6 w_i rho c_i.u_w`;
`q >= 1/2`: `f_i = f*_opp(x) / (2q) + (2q - 1) / (2q) f*_i(x) + 6 w_i rho c_i.u_w / (2q)`.
The expressions are the static ones plus the wall term, so a body at rest gives the static
solid's populations bit for bit (test `fixed_body_equals_static_solid`).

Loads. `force` is the Galilean-invariant momentum exchange of Wen, Zhang, Tu, Wang and Fang
(2014), equations 5 to 7: on each link the population going in, `f*_opp(x)` with velocity
`-c_i`, and the one coming back, `f_i(x)`, are counted with their velocities relative to the
wall, `F = (-c_i - u_w) f*_opp(x) - (c_i - u_w) f_i(x)`, summed over the links of the body,
torque `(x_w - p) x F`. The spec planned to add the covered and refilled cells on top; the
momentum balance test shows that this counts the same momentum twice (the `u_w` term already
carries the momentum of the mass the moving wall exchanges with the fluid), so `force` follows
the paper and leaves them out. `exchange_force` is the plain exchange `-(f*_opp + f_i) c_i`
plus covered minus refilled momentum: it equals minus the fluid's momentum change to rounding,
but it jumps every time a cell flips. Use `force` for loads, `exchange_force` for budgets.

Determinism: re-voxelization and link building are pure functions of the pose and the previous
state, collected in index order and sorted; per-body loads are summed per plane, then in z order.
The thread count does not change any bit (test `moving_bodies_bitwise_identical_on_any_thread_count`,
1, 2, 5, 16 threads, two moving bodies, LES, inlet, outlet, one body crossing the periodic
faces). With no body none of this runs: populations, forces and torques of the HEAD solver
were compared bit for bit on two set-ups covering inlets, outlets, slip and moving walls, LES,
porosity, sponge, Bouzidi links and a force field (160,522 values, all equal).

### Validation (2026-11-29, `cargo test --release -p viaform-fluid --test motion`)

| Check | Reference | ViaForm | Error |
|---|---|---|---|
| Taylor-Couette, inner cylinder turning at wall speed 0.01, `R1 = R2 / 2`, tau 0.8, 2D, outer wall static Bouzidi, inner wall a moving body: `R2 = 8` cells | `u(r) = A r + B / r`; torque per unit length `4 pi mu omega R1^2 R2^2 / (R2^2 - R1^2)` | profile L2 5.3e-3, torque x 0.99997 | -0.003 % |
| same, `R2 = 16` | same | profile L2 1.9e-3, torque x 1.0021 | +0.21 % |
| same, `R2 = 32` | same | profile L2 3.2e-4, torque x 1.0004 | +0.04 % |
| Galilean check: cylinder D = 10 moving at 0.02 through fluid at rest, periodic 96 x 48 box, tau 0.65 (Re 4), against the same cylinder fixed with the fluid starting at -0.02 | the fixed body's drag (no moving-wall terms) | impulse over steps 250 to 3000: `force` -0.12 %, worst 250-step window 0.32 %; `exchange_force` +0.015 %, worst window 0.32 % | **< 0.3 %** |
| same, scatter about a 50-step running mean, in mean drag | the fixed body: 24.4 % | `force` 23.7 % (23.8 % with the equilibrium refill), `exchange_force` 173 % | the box's ringing |
| same, step jitter: rms of the second difference `f(k+1) - 2 f(k) + f(k-1)` over steps 300 to 3000, in mean drag (2026-11-29) | the fixed body: 0.33 % | `force` 1.49 % with the non-equilibrium refill, 3.77 % with the equilibrium refill; `exchange_force` 420 % | 2.5 x less |
| prop5 spinning (`spinning_prop5_load_jitter`, `--ignored`), 56 cells across, periodic 72 x 72 x 20, tip speed 0.04 after a 100-step ramp, regularized + LES at tau 0.52, steps 250 to 500, 5.2 cells flipping per step | | step jitter of the axis torque 54 % (53.6 % equilibrium refill, 54.3 % non-equilibrium), thrust 143 % / 146 % of a small mean thrust; the same absolute torque jitter (about 1.4 to 1.8) at tau 0.6 and 0.8 | refill not the cause |
| Momentum balance: sphere r = 4.3 moving at (0.03, 0.01, -0.005) and spinning at 0.004 rad/step about (0, 1, 1), 60-step ramp, periodic 32 x 24 x 24 box, 1200 steps (2161 cells covered, 2171 refilled) | fluid momentum change = minus impulse | `exchange_force`: residual 1.1e-11 of a change of 295; `force`: residual 0.39 % with the non-equilibrium refill, 0.40 % with the equilibrium one (GI plus covered and refilled cells would be 16.7 %) | exact / 0.4 % |
| Thin and box-long bodies on periodic axes: cylinder r = 5 at 0.02 in a 48 x 32 x 1 box, finite (length 2) against unbounded, 200 steps; length 6 in a 48 x 32 x 6 box against unbounded, 150 steps | the unbounded cylinder | 1 cell: 78 body cells, masks and populations bit for bit; 6 cells: masks equal every step, mean drag +0.10 % (cap ray hits on links that cross the period) | exact / 0.1 % |
| Body at rest against a static solid with the same Bouzidi distances | | populations bit for bit, force to 1e-12 | exact |
| Determinism, two moving bodies, 1 / 2 / 5 / 16 threads | | populations and loads | bitwise equal |

The Taylor-Couette profile converges at about second order between `R2 = 16` and 32 (1.9e-3
to 3.2e-4); the torque error is a few tenths of a percent at all three sizes. The rotating
cylinder never changes its voxel mask, so this checks the moving-wall rule and the
Galilean-invariant torque, not the refill; the Galilean and momentum tests check the refill.

### Limits and next steps

- Load noise. The "24 % step scatter" reported before 2026-11-29 measured the slow acoustic
  ringing of the periodic box after the impulsive start, not the refill: the fixed body has the
  same 24.4 %. The step jitter proper (second difference) is 3.8 % of the mean drag with the
  equilibrium refill and 1.5 % with the non-equilibrium one (0.33 % for the fixed body). On a
  rotor with blades two to three cells thick (prop5 at 56 cells across) the torque jitter is
  about 54 % of the mean whatever the refill (the variants tried: first and second order
  non-equilibrium along the normal, a `w`-weighted mean of the neighbours' non-equilibrium,
  density from the normal neighbour, full linear extrapolation of the populations, which
  doubled the 2D jitter, and spreading a covered cell's mass to its neighbours, which made it
  250 times worse since the moving-wall term already carries that mass). It stays at the same
  absolute size when the viscosity is tripled, so it comes from the discrete link set changing
  as cells flip (Bouzidi links with `q` near 0 or 1 swap for links one cell over), not from the
  flow. Remedies, not done: finer voxels across the blades, a quadratic interpolated
  bounce-back, an immersed-boundary or partially saturated cell treatment (the latter now
  exists as `WallModel::Psm`, see "Partially saturated walls" below), or for FW-H a
  low-pass of the loads above the resolved acoustic band (a lattice wave needs about ten steps
  per period anyway).
- A body must be smaller than the box minus four cells along every periodic axis it is not
  invariant along; a body that moves more than about one cell per step skips cells (the
  method assumes the wall moves less than a link per step, as LBM's Mach limit implies anyway).
- Bodies are one-way: no Newton-Euler integration of free bodies from their loads yet (the
  loads are ready for it; free bodies also need the internal-fluid correction).
- Mass is not conserved exactly at moving walls (interpolated bounce-back, refill); the drift
  stays small at lattice Mach numbers of 0.1 and below.
- Thermal (`thermal.rs`) does not know about bodies.
- Rotating reference frame (MRF) for steady hover, not done. It would add the Coriolis and
  centrifugal terms as a Guo force field in a cylindrical region around the rotor and hold the
  blades still in that frame, which is valid for a steady, axisymmetric-on-average flow with an
  isolated rotor (hover, no nearby frame arms or ground within the region), and needs a
  frame-interface treatment where the region meets the fixed frame. The moving-body solver is
  the reference for anything unsteady: blade-vortex interaction, arms under the rotor,
  forward flight, tonal noise for FW-H.

On the GPU (mirrored 2026-11-29): the host (`gpu/bodies.rs`, which replays `update_bodies`)
picks, per refilled cell `x`, the link `k` maximising `c_k.n / |c_k|` over the old fluid
neighbours with `n = -sum_i w_i c_i [x + c_i solid]` (solid: static or owned by any body after
the new owners; old fluid: not solid, not owned, not refilled this step; ties to the lowest
`k`), and sends `j1 = x + c_k` and, when it was old fluid too, `j2 = x + 2 c_k` (periodic wrap,
`j2 != x`), else a marker, in the two free words of the refill record. The `refill` kernel adds
`2 g_i(j1) - g_i(j2)`, or `g_i(j1)` without `j2`, with `g_i(y) = f*_i(y) - f_eq,i(rho(y), u(y))`
from the previous step's buffer and macroscopic field. `GpuSolver::set_refill` selects the
scheme (default `Refill::NonEquilibrium`) and `from_solver` takes the CPU's. All refills read
the previous state only, so their order does not matter. GPU against CPU with the default
scheme: prop5 spinning in a 96 x 96 x 24 box, mean thrust 2.5e-6 and axis torque 1.7e-6
apart; the moving-body hand-over within 1.5e-6 of `umax` with either scheme.

References for this section:

- D. Wen, C. Zhang, J. Tu, J. Wang, H. Fang, Galilean invariant fluid-solid interfacial dynamics in lattice Boltzmann simulations, J. Comput. Phys. 266 (2014) 161-170 (arXiv:1303.0625).
- P. Lallemand, L.-S. Luo, Lattice Boltzmann method for moving boundaries, J. Comput. Phys. 184 (2003) 406-421.
- A. Caiazzo, Analysis of lattice Boltzmann nodes initialisation in moving boundary problems, Prog. Comput. Fluid Dyn. 8 (2008) 3-10.
- C. Peng, Y. Teng, B. Hwang, Z. Guo, L.-P. Wang, Implementation issues and benchmarking of lattice Boltzmann refilling schemes for moving immersed boundary problems, Comput. Fluids (2016): a comparison of equilibrium, extrapolation and equilibrium plus non-equilibrium refills.
- R. A. Brownlee, A. N. Gorban, J. Levesley, Stability and stabilization of the lattice Boltzmann method, Phys. Rev. E 75 (2007) 036711 (non-equilibrium limiters, the idea behind the thermal limiter).
- M. Bouzidi, M. Firdaouss, P. Lallemand (2001) and A. J. C. Ladd (1994), as above.

### Partially saturated walls (`WallModel::Psm`, 2026-11-29)

Why: under bounce-back a moving body is re-voxelized every step, so cells flip between solid
and fluid; each flip refills or removes a cell and emits a pressure pulse, the loads jitter
by about 50 % per step on prop5 and every FW-H surface hears 90 to 104 dB of numerical noise
(spec `2026-11-29-fluid-general-module-design.md`, "moving-wall noise"). The partially
saturated method (PSM) of Noble and Torczynski (1998) gives every cell a solid fraction
`eps` in [0, 1] instead, which a moving wall changes smoothly.

API: `Body::with_wall(WallModel::Psm)` (`motion::WallModel`, default `BounceBack`, which is
unchanged), `Body::with_psm_samples(n)` (sub-samples per axis, default 4, 1 to 16),
`Solver::psm_fraction(i)` and `Solver::psm_cell_count()`. Case API: `motion.wall: "psm"`
(`CASE.md`). Bounce-back and PSM bodies can share a solver; static solids and bounce-back
cells keep priority over PSM cells, the lower body index wins between PSM bodies.

Solid fraction. Each step, at the mid-step pose, every cell centre of the body's sweep box
is tested with the body's `contains` through the inverse pose (the same test the bounce-back
path uses: primitives, unions, `Shape::Mesh` with its winding number and BVH). A cell whose
3 x 3 x 3 neighbourhood of centres is mixed, or that touches such a cell, is in the surface
band; away from it `eps` is 0 or 1 from the centre. In the band, with `n` sub-samples per
axis (`Body::with_psm_samples`, default 4):

- `PsmFraction::Lines` (default): for each axis, `n x n` segments cross the cell at the
  transverse offsets `(s + 1/2) / n - 1/2`; each is tested at `n + 1` points and every
  interval that changes state is bisected 10 times, so its covered length is known to
  `1 / (1024 n)` (`PSM_BISECT`). The axis estimate is the mean covered length. The three
  estimates are averaged with weights `W_a^2`, where `W_a` sums `4 s (1 - s)` over the
  crossings of axis `a` at the position `s` in [0, 1] along the segment: a crossing near a
  segment end (a segment almost parallel to the wall, about to gain or lose it) weighs almost
  nothing, so the weights themselves change smoothly as the wall moves. The fraction is then
  continuous in the pose to the bisection resolution: it moves with the wall instead of
  stepping.
- `PsmFraction::Points`: the share of the `n^3` sub-points inside (64 at the default), the
  textbook estimate. It steps by `1 / n^3` whenever a sub-point crosses the wall, and with the
  `B` weighting below these steps are amplified near `eps = 1`
  (`dB / deps = (tau - 1/2)(tau + 1/2) / ((1 - eps) + tau - 1/2)^2`, 11 at `tau = 0.6` and 51
  at `tau = 0.52` when `eps = 1`): the measurements below show it removes only part of the
  noise.

On a periodic axis whose window is the whole period (a 2D case with one cell along z) the
neighbourhood test wraps, so a 2D body has a real interior. Cells with `eps = 1` outside the
band (the deep interior) are set to `f_eq(rho, u_s)` instead of the operator below, which
holds the fluid inside at the body velocity without carrying its non-equilibrium around.

The local body velocity `u_s = v + omega x (x - p)` is taken at the cell centre, the lever
arm is `x - p`. The cells are listed in index order; a dense per-cell index (4 bytes a cell,
allocated with the first PSM body) finds them in the pass.

Collision. With `B = eps (tau - 1/2) / ((1 - eps) + (tau - 1/2))` (Noble and Torczynski's
second weighting, `tau` the molecular relaxation time) and `f*` the post-streaming
populations of the cell,

`f_i = (1 - B) f_i^fluid + B f_i^s`, `f_i^s = f_eq,i(rho, u_s) + k (f*_opp(i) - f_eq,opp(i)(rho, u))`,
`k = 1 - 0.02 B`,

where `f^fluid` is the cell's normal collision (BGK or regularized, LES, Guo forcing) and
`rho`, `u` are the fluid density and velocity of the cell. The factor `k` (`PSM_DAMP` = 0.02
in `solver.rs`, VF-49) gives the bounced non-equilibrium a weak dissipation; without it the
interior of a rotating body drains, see "Interior drift (fixed)" below. `Body::with_psm_weighting`
selects `PsmWeighting::Tau` (this `B`, default) or `PsmWeighting::Linear` (`B = eps`, Noble
and Torczynski's first weighting, smoother in `eps` but with a viscosity-dependent effective
wall position). This is the paper's own solid
operator, `Omega^s_i = f*_opp(i) - f_eq,opp(i)(rho, u) + f_eq,i(rho, u_s) - f*_i` (the
bounce-back of the non-equilibrium part around the solid velocity), written as
`f* + Omega^s` (with `k = 1`). Chosen over the superposition variant `Omega^s_i = f_eq,i(rho, u_s) - f*_i +
(1 - 1/tau)(f*_i - f_eq,i(rho, u))` (Holdych 2003) because it is the operator the B weighting
was derived for, it reduces to a bounce-back of the non-equilibrium in a fully covered cell
(no-slip at `u_s` without relaxing the stress), and it is the one the DEM-LBM literature
validated for moving bodies (Strack and Cook 2007; Owen, Leonardi and Feng 2011;
Galindo-Torres 2013); Kruger et al. (2017) present both. Both conserve mass exactly, and so
does the damped form (the non-equilibrium carries no mass and, with `u = j / rho`, no
momentum, so `k` changes neither).

Loads. The momentum the solid term gives the fluid in a cell is `B sum_i c_i (f_i^s - f*_i)`;
its opposite is the cell's force on the body, torque `(x - p) x F`, summed over all cells of
the body per plane and then in z order (deterministic). Every cell stays fluid, so this is
exactly minus the fluid's momentum change: `force` and `exchange_force` are the same number,
`covered` and `refilled` are 0. The loads therefore include the inertia of the fluid carried
inside the body (it is held at `u_s` with `B = 1`): zero in steady translation and steady
rotation, `m_inside a` while the body accelerates (a spin-up ramp). Guo forcing in a PSM cell
is weighted by `1 - B`, so a uniform body force does not act on the fluid inside a body.

Cost: one inside test per cell of the sweep box, plus in the surface band `3 n^2 (n + 1)` tests
and 10 per crossing (`Lines`, about 240 + 480 = 720 at `n = 4` for a band cell the wall
crosses) or `n^3` (`Points`, 64), every step; two equilibria per PSM cell in the pass. No cell
kind ever changes. For a mesh body every test is a winding number, so a large rotor on the
CPU spends most of its step in the fraction; a cheaper estimate (a signed distance per cell,
or reusing the previous step's crossings) is the obvious next optimisation.

GPU: not ported. `GpuSolver::add_body` rejects a PSM body (`not_available`); the case API runs
any case with a PSM body on the CPU (`gpu_unsupported` warning when the GPU is built in). The
multigrid hierarchy (CPU) takes PSM bodies through `Solver::add_body` on their level; the
interface check only sees solid cells, so a PSM body relies on its envelope to stay clear of
the level interfaces.

Validation (2026-11-30, after the VF-49 damping, `cargo test --release -p viaform-fluid --test
psm`, CPU, 2D lattices, all against interpolated bounce-back on the same case; the machine was
shared, so no timings; the 2026-11-29 numbers without the damping are in brackets):

| check | target | bounce-back | PSM (Lines, Tau, default) | other PSM variants |
|---|---|---|---|---|
| Taylor-Couette torque / analytic, R2 = 16 / 32, tau 0.8, 12000 steps | within 2 % | +0.30 % / +0.05 % | -1.82 % / -0.55 % (-1.95 % / -0.65 %), now steady | case API (mm units, R1 = 8, R2 = 16 cells, 4157 steps): -0.84 % (-1.3 %) |
| spinning 24-sided prism r = 10, tip 0.04, tau 0.6: probe pressure rms, band 0.05 to 0.5 per step | 30 dB under bounce-back | 2.65e-6 (0.24 cells flipping per step) | 5.20e-8, 34.1 dB under (8.83e-8, 29.6 dB) | Points: 12.8 dB (11.8 dB) |
| same, rms about a quadratic trend / second difference | | 5.75e-6 / 4.36e-7 | 25.2 dB / 29.6 dB under (23.4 / 27.1 dB) | Points: 11.2 / 7.6 dB (11.2 / 7.3 dB) |
| rotating plate 24 x 2.5, tip 0.04, tau 0.6: axis torque step jitter (std of step differences over mean) | 10x lower | 13.58 % | 1.73 %, 7.9x, second differences 17.5x (unchanged: 7.9x, 17.4x) | Points 2.9x; Linear 17.2x |
| same at tau 0.52 + Smagorinsky 0.14 | | 37.84 % | 7.39 %, 5.1x, second differences 9.7x (unchanged) | Points 2.0x; Linear 17.3x |
| plate mean axis torque against bounce-back, tau 0.6 / 0.52 | | | -4.0 % / -1.7 % (unchanged) | Linear +5.4 % / +14.7 % |
| Galilean: cylinder D = 10 moving at U through rest against fixed in a stream at -U, impulse over 2750 steps, tau 0.65 | a few % | (motion.rs tests) | -0.023 %, worst 250-step window 0.13 % (-0.039 %, 0.25 %) | fixed PSM against fixed bounce-back drag -0.56 % (-0.54 %) |
| momentum balance: impulse on the body against the fluid's momentum change | exact | | residual 2.6e-12 | bitwise identical on 1, 3, 7 threads |
| interior mass: cylinder r = 8, wall speed 0.02, tau 0.8, periodic 40 x 40, mean density of the covered cells over 20000 steps after the first 1000 | within 1e-4 | | 1.1e-6 (4.5e-2) | |

One of the four targets is missed by a small margin with the default and is guarded at the
level reached (plate jitter at 5x and 3x): the plate jitter is 7.9x instead of 10x. The
silence target is met since VF-49 (34.1 dB; it was 29.6 dB while the interior drained,
now guarded at the 30 dB target). What remains on the plate is not step
noise: the step differences have a lag-1 autocorrelation of +0.68, the second differences
fall 17x, and 8 sub-samples per axis change little (1.59 %): it is a smooth modulation of
the load at the cell-passing frequency, the residual lattice anisotropy of a diffuse wall.
`PsmWeighting::Linear` removes more of it (17x at both viscosities) because `B = eps` is not
steep near `eps = 1`, but it moves the effective wall with `tau`, visible as a 5 % to 15 %
shift of the mean torque, so it stays an option, not the default.

Limits and open problems:

- Interior drift (fixed, VF-49, 2026-11-30). With the paper's operator (`k = 1`) the fluid
  inside a rotating PSM body drained to the outside (Taylor-Couette R2 = 16: mean density
  inside 0.9992 at 1000 steps, 0.9884 at 21000; the torque ratio 0.984 at 1000 steps, 0.977
  at 51000, never steady), whatever the collision (BGK or regularized). Cause, measured per
  solid-fraction class: the bounce-back of the non-equilibrium has no dissipation, so in the
  fully covered cells of the surface band (`eps = 1`, `B = 1`) the non-equilibrium goes back
  and forth along every link between two such cells and is never relaxed. The `O(u^2)`
  source of the rotation piles up there linearly (rms of the non-equilibrium stress 1.5e-3 at
  1000 steps, 4.3e-3 at 3000, against 1.4e-4 in the fluid and 0 in the deep interior), and
  through the second-order streaming term (`rho(t + 1) = rho - div j + 1/2 div div Pi`) the
  divergence of that stress at the edge of the covered layer drives the fluid out of the
  body; the density step across the band followed the stress (1.25e-3, 3.26e-3, 6.03e-3 at
  1000, 3000, 6000 steps). It is second order in the wall speed (twice the speed, 4x the
  loss), independent of the direction and absent at rest; `eps` does not change in time in
  this case, the operator conserves mass in every cell, and the total mass was conserved:
  the leak is a flux. Relaxing only the trace (isotropic part) of the bounced stress left the
  drain unchanged (the shear part also piles up and drives it). Removing the stress where `B =
  1` (equilibrium in every covered cell) stopped the drain but moved the wall (torque 0.973
  instead of 0.983 at R2 = 16) and, on a moving faceted body where cells cross `eps = 1` every
  step, cost 11 dB of silence (18.9 dB under bounce-back); relaxing all of it by `1 / tau`
  (the superposition operator's 9 % loss again, 0.900) or by `B^p / tau` (0.947 to 0.965) moved
  the wall more. The fix keeps the operator and only damps the bounced non-equilibrium by
  `0.02 B` per step: the stress saturates at the fluid level (1.5e-4), the interior holds
  (0.999805 at 1000 steps, 0.999798 at 6000, the rest of the change being the outer Bouzidi
  wall's own mass error), the torque is steady (relative change 1e-6 over 5000 steps) and
  within 0.1 % of the undamped value at 1000 steps; 0.1 also holds the mass but costs 0.5 %
  of torque. A PSM case now reaches a steady state, though the Taylor-Couette test still uses
  a fixed run of 12000 steps.
- Thin bodies. A partially saturated wall is a diffuse, slightly permeable wall about one cell
  thick: the plate above is 2.5 cells thick and its PSM torque is 4 % under bounce-back at
  tau 0.6. A part 2 to 3 cells thick (a propeller blade at 0.3 mm) has no interior with `eps =
  1` and lets some flow through; expect a few percent on loads and a thicker effective
  section. Resolve blades with at least 4 to 5 cells of thickness before trusting PSM loads
  beyond that level.
- `B` (Tau weighting) is steep near `eps = 1` at low `tau` (`dB / deps` 51 at `tau = 0.52`), so
  any noise in `eps` is amplified there: the Points estimate is not good enough at low
  viscosity, use Lines.
- Cost (see above), CPU only.

References for PSM:

- D. R. Noble, J. R. Torczynski, A lattice-Boltzmann method for partially saturated
  computational cells, Int. J. Mod. Phys. C 9 (1998) 1189-1201.
- D. R. Holdych, Lattice Boltzmann methods for diffuse and mobile interfaces, PhD thesis,
  University of Illinois at Urbana-Champaign (2003).
- O. E. Strack, B. K. Cook, Three-dimensional immersed boundary conditions for moving solids
  in the lattice-Boltzmann method, Int. J. Numer. Meth. Fluids 55 (2007) 103-125.
- D. R. J. Owen, C. R. Leonardi, Y. T. Feng, An efficient framework for fluid-structure
  interaction using the lattice Boltzmann method and immersed moving boundaries, Int. J.
  Numer. Meth. Eng. 87 (2011) 66-95.
- S. A. Galindo-Torres, A coupled discrete element lattice Boltzmann method for the
  simulation of fluid-solid interaction with particles of general shapes, Comput. Methods
  Appl. Mech. Engrg. 265 (2013) 107-119.
- T. Kruger, H. Kusumaatmaja, A. Kuzmin, O. Shardt, G. Silva, E. M. Viggen, The Lattice
  Boltzmann Method: Principles and Practice, Springer (2017), section 11.

## Aeroacoustics (VF-49)

`fluid/src/acoustics.rs` turns sampled surface data into far-field noise and listening metrics.
It does not depend on the solver: the input is a set of flat panels with pressure (solid wall)
or density, velocity and pressure (permeable surface) per source time step.

### API

- `Panel { centroid, normal, area }`, `Motion::{Fixed, Spin { origin, axis, omega, angle0 },
  Poses(Vec<Pose>)}`, `Surface::new(panels, motion, Kind::{Solid, Permeable}, t0, dt)`.
  Data are time-major (`k * panels + i`), absolute pressure and density, fluid velocity in the
  body frame.
- Solver hook: `surface.record_permeable(|point| (rho, u, p))` or `record_solid(|point| p)`,
  once per recorded step, with the body-frame panel centroid at that step;
  `sample_permeable(panels, motion, t0, dt, steps, |point, t| (rho, u, p))` for a field given
  as a function of time. Surface builders: `permeable_box(center, half, [nx, ny, nz])`,
  `permeable_cylinder(center, axis, radius, length, n_theta, n_axial, n_rings)`.
- `Medium { rho0, c0, p0, flight }`: `flight` is the body frame's velocity through the still
  medium. `Observer::body(x)` moves with the body (wind tunnel), `Observer::medium(x)` is fixed
  in still air (ground microphone, hears the Doppler shift).
- `fwh(&surface, &medium, &observers, dt_obs) -> Vec<Signal { t0, dt, thickness, loading }>`.
- Post-processing: `fft` (radix 2, Bluestein otherwise), `welch` (Hann, Pa^2/Hz, one-sided),
  `Psd::narrowband`, `third_octaves(psd, k_lo, k_hi, BandFilter::{Ideal, Butterworth})`,
  `oaspl`, `a_weight`, `overall_dba`, `tones(x, t0, dt, freqs)` (least-squares amplitude and
  phase at given harmonics), `loudness_iso532_1`, `loudness_bands`, `sharpness_din45692`,
  `tonality`, `psychoacoustic_annoyance`, and `psychoacoustics(p, fs, field)` for all at once.

### Method

- FW-H (Ffowcs Williams and Hawkings 1969) with Di Francescantonio's permeable sources
  Q = rho0 v_n + rho (u_n - v_n), L_i = p' n_i + rho u_i (u_n - v_n), in Farassat's formulation
  1A (NASA/TM-2007-214853): thickness Qdot / (r (1 - M_r)^2) + Q (r Mdot_r + c (M_r - M^2)) /
  (r^2 (1 - M_r)^3), loading Ldot_r / (c r (1 - M_r)^2) + (L_r - L_M) / (r^2 (1 - M_r)^2) +
  L_r (r Mdot_r + c (M_r - M^2)) / (c r^2 (1 - M_r)^3), over 4 pi, times the panel area. The
  solid variant sets u = v (Q = rho0 v_n, L = p' n). Quadrupoles outside the surface are left
  out. Thickness and loading are returned apart.
- Everything runs in the still-medium frame: positions gain `flight t`, velocities `flight`.
  Rigid motion: `Spin` has analytic velocity and acceleration, `Poses` uses fourth-order
  central differences of the panel positions; Qdot and Ldot are fourth-order central
  differences in source time (so the rotation of n is included).
- Source-time dominant: for each panel and source sample the reception time solves
  |x0 + v_obs t - y| = c (t - tau) exactly (a quadratic, also for an observer moving with the
  body), and each panel's irregular (t_k, value) series goes onto the uniform observer grid
  with a four-point Lagrange cubic. The observer window is the interval every panel covers
  (source duration minus the spread of propagation times and a few stencil samples). Panels
  run in parallel (rayon).
- Third octaves: base-ten centres 1000 10^(k/10), edges 10^(+-1/20) (IEC 61260-1). `Ideal`
  integrates the PSD between the edges; `Butterworth` weights it by the third-order
  Butterworth power response 1 / (1 + (Q (f / f_c - f_c / f))^6), Q = 4.318.
- A-weighting: IEC 61672-1:2013 annex E closed form.
- Loudness: ISO 532-1:2017 section 5 (Zwicker, stationary; same tables as DIN 45631 and the
  1991 program by Zwicker et al.), unrounded, specific loudness on the 0.1 Bark grid. Levels
  come from Butterworth bands, as the standard expects real filters (see the numbers below).
- Sharpness: DIN 45692:2009, S = 0.11 int N' g z dz / int N' dz, g = 1 up to 15.8 Bark,
  0.15 exp(0.42 (z - 15.8)) + 0.85 above.
- Tonality (simple, Aures-type): Terhardt tone picking (local PSD maximum 7 dB above the bins
  3 to 6 away, above the threshold in quiet), excess dL over the noise in one critical band
  (Zwicker and Terhardt bandwidth), w = (1 + 0.2 (f/700 + 700/f)^2)^-0.5 (1 - exp(-dL/15)),
  w_T = sqrt(sum w^2), w_Gr = 1 - N_noise / N (loudness without the tonal lines),
  T = (w_T / w(1 kHz))^0.29 w_Gr^0.79, so a 1 kHz pure tone is 1 tu. No partial masking between
  tones and no tonal bandwidth: use it to rank designs.
- Psychoacoustic annoyance (Fastl and Zwicker, Psychoacoustics 2007, 16.3; Widmann 1992):
  PA = N5 (1 + sqrt(w_S^2 + w_FR^2)), w_S = (S - 1.75) 0.25 log10(N5 + 10) above 1.75 acum,
  w_FR = 2.18 N5^-0.4 (0.4 F + 0.6 R). N5 is the stationary loudness; fluctuation strength F
  and roughness R are inputs (0 by default), not computed.

### Validation (2026-11-29, `cargo test --release -p viaform-fluid --test acoustics`, 2.8 s)

Analytic fields are exact solutions of linear acoustics (rho' = p' / c^2), sampled on the
surface and compared with the analytic pressure at the observer on the same grid
(amplitude and phase from a least-squares fit at the source frequency, rms error relative to
the analytic rms).

Stationary poles at 500 Hz (lambda 0.68 m), permeable cube of half side 0.3 m, 32 samples per
period, observers at 5 m (obs 0 on x, obs 1 off axis); worst of the two observers:

| pole | panels per edge (total) | amplitude dB | phase deg | rms error |
|---|---|---|---|---|
| monopole | 4 (96) | 0.206 | 3.12 | 6.1e-2 |
| monopole | 8 (384) | 0.048 | 0.71 | 1.4e-2 |
| monopole | 16 (1536) | 0.011 | 0.17 | 3.3e-3 |
| monopole | 32 (6144) | 0.0023 | 0.043 | 8.0e-4 |
| dipole | 4 (96) | 0.140 | 0.64 | 2.0e-2 |
| dipole | 8 (384) | 0.033 | 0.12 | 4.4e-3 |
| dipole | 16 (1536) | 0.0079 | 0.027 | 1.0e-3 |
| dipole | 32 (6144) | 0.0015 | 0.0068 | 2.1e-4 |

Second order in panel size (midpoint panels), as expected.

Rotating monopole (Lienard-Wiechert potential of a point source on a 0.2 m circle at Mach 0.3,
strength at 400 Hz) through a permeable cylinder (R 0.35 m, L 0.3 m), fixed or spinning with
the source (`Motion::Spin`), observers at about 4 m: 256 panels, rms error 4.3e-2 and
2.2e-2 (amplitude at 400 Hz -0.43 and +0.11 dB); 1024 panels, 9.0e-3 and 5.6e-3 (-0.061 and
+0.032 dB). The spinning surface gives the same numbers to three digits.

Convected monopole (500 Hz) in flight at Mach 0.3 (`Medium::flight`), 16 panels per cube edge:
rms error 3.5e-3 ahead (body observer at (4, 0, 1)), 3.2e-3 behind, 4.0e-3 to the side, 3.2e-3
for a ground observer; ahead is 5.3 dB louder than behind (convective amplification).

Gutin tone: B = 3 compact forces (solid panels, 50 N thrust, 3 N m torque) at 0.8 R, R = 1 m,
observer at 100 m, loading part against Gutin's far-field formula, harmonics 1 to 5 of the
blade-passing frequency:

| tip Mach | theta 105 deg, errors dB (m = 1..5) | theta 60 deg, errors dB (m = 1..5) |
|---|---|---|
| 0.2 | 0.005, 0.004, 0.004, 0.003, -0.16 | 3.2, 2.6, 2.4, 2.3, 1.9 |
| 0.3 | 0.002, 0.002, 0.002, 0.002, 0.001 | 0.046, 0.034, 0.030, 0.028, 0.022 |
| 0.4 | 0.002, 0.001, 0.001, 0.001, 0.001 | 0.012, 0.008, 0.007, 0.006, 0.006 |
| 0.5 | 0.001, 0.001, 0.001, 0.001, 0.001 | 0.005, 0.004, 0.003, 0.003, 0.002 |

At Mach 0.2 and 60 deg the thrust and torque terms of Gutin's formula nearly cancel
(-T cos(theta) + Q c / (Omega Re^2) = -1.6 N against 25 N each), the tone is at -22 dB, and the
near-field terms that Gutin drops but 1A keeps decide the level; elsewhere the worst error
above -20 dB is 0.046 dB. The m = 5 level at Mach 0.2, 105 deg is -148 dB, at the floor of the
interpolation.

Post-processing: FFT equal to a direct DFT for N = 1, 2, 12, 64, 100, 127 (1e-9); Welch power
of a 1 Pa sine 93.98 dB within 0.05 dB and white-noise Parseval within 2 %; A-weighting
within 0.050 dB of every IEC 61672-1 table value from 10 Hz to 20 kHz (the table is rounded to
0.1 dB). ISO 532-1: the 1 kHz 40 dB tone gives 1.017 sone (40.24 phon) through Butterworth
bands (800 Hz and 1.25 kHz bands at 21.7 dB), and 0.927 sone if the tone is entered as a
single band; 60 dB gives 4.10 sone (60.4 phon). Sharpness of the 1 kHz band at 60 dB 1.07
acum, of the 4 kHz band 3.05 acum. Tonality: 1 kHz tone 1.000 tu, white noise 0.000 tu, the
tone at 60 dB in noise 0.22 tu.

### Limits and next steps

- Quadrupoles outside the surface are neglected: place a permeable surface around the wake
  region that matters, and expect wake crossings (end-cap errors) on open wakes; no end-cap
  averaging (Shur et al. 2005) yet.
- Rigid motion only (one pose per step for the whole surface); deforming surfaces need per
  panel kinematics. Flight speed is constant.
- Panels are midpoint quadrature (second order); a supersonic panel (M_r near 1) is not
  handled (the Doppler factor blows up).
- ISO 532-1 is the stationary method; time-varying loudness (N5 from a loudness history),
  fluctuation strength and roughness are not computed, so PA takes F and R as inputs.
  Levels come from ideal or Butterworth bands on a Welch PSD, not the standard's exact filter
  bank. Tonality is a simplified Aures model.
- No atmospheric absorption here (the prop module has ISO 9613-1).
- Not yet wired to the solver or the JSON facade: the solver hook is a closure per recorded step.

### References (aeroacoustics)

- J. E. Ffowcs Williams, D. L. Hawkings, Sound generation by turbulence and surfaces in arbitrary motion, Phil. Trans. R. Soc. A 264 (1969) 321-342.
- F. Farassat, Derivation of formulations 1 and 1A of Farassat, NASA/TM-2007-214853 (2007).
- K. S. Brentner, F. Farassat, Modeling aerodynamically generated sound of helicopter rotors, Prog. Aerosp. Sci. 39 (2003) 83-120.
- P. di Francescantonio, A new boundary integral formulation for the prediction of sound radiation, J. Sound Vib. 202 (1997) 491-509.
- D. Casalino, An advanced time approach for acoustic analogy predictions, J. Sound Vib. 261 (2003) 583-612.
- L. Gutin, On the sound field of a rotating propeller, NACA TM 1195 (1948, from the 1936 Russian original).
- L. I. Bluestein, A linear filtering approach to the computation of discrete Fourier transform, IEEE Trans. Audio Electroacoust. 18 (1970) 451-455.
- P. D. Welch, The use of fast Fourier transform for the estimation of power spectra, IEEE Trans. Audio Electroacoust. 15 (1967) 70-73.
- IEC 61672-1:2013 Electroacoustics, Sound level meters, Part 1; IEC 61260-1:2014 Octave-band and fractional-octave-band filters.
- ISO 532-1:2017 Methods for calculating loudness, Part 1: Zwicker method; E. Zwicker, H. Fastl, U. Widmann, K. Kurakata, S. Kuwano, S. Namba, Program for calculating loudness according to DIN 45631 (ISO 532B), J. Acoust. Soc. Jpn. (E) 12 (1991) 39-42.
- DIN 45692:2009 Measurement technique for the simulation of the auditory sensation of sharpness.
- W. Aures, Berechnungsverfahren fur den sensorischen Wohlklang beliebiger Schallsignale, Acustica 59 (1985) 130-141; E. Terhardt, G. Stoll, M. Seewann, Algorithm for extraction of pitch and pitch salience from complex tonal signals, J. Acoust. Soc. Am. 71 (1982) 679-688.
- E. Zwicker, E. Terhardt, Analytical expressions for critical-band rate and critical bandwidth as a function of frequency, J. Acoust. Soc. Am. 68 (1980) 1523-1525.
- H. Fastl, E. Zwicker, Psychoacoustics: Facts and Models, 3rd ed., Springer (2007), section 16.3 (psychoacoustic annoyance).

## Grid refinement (VF-49)

Static nested blocks on the CPU solver, so a small body (a 5-inch propeller blade, chord about
10 mm, needing 0.2 to 0.3 mm cells near it) can sit in a domain several diameters wide. Code:
`fluid/src/multigrid.rs` (`viaform_fluid::multigrid`) and the coupling hooks at the end of
`fluid/src/solver.rs`; tests in `fluid/tests/multigrid.rs`
(`cargo test --release -p viaform-fluid --test multigrid`; the cylinder comparison is
`-- --ignored`).

### Method

| Piece | Choice |
|---|---|
| Levels | Level 0 is the whole domain; level `l + 1` is one axis-aligned block of level `l` cells (`Block { lo, hi }`, upper bound excluded), refinement ratio 2, one `Solver` per level. Cells nest by volume (cell-centred, each coarse cell holds 2 x 2 x 2 fine cells, fine cell `k` at coarse coordinate `lo - 1/4 + k/2`), so domain walls sit at the same place on every level and a block may run up to a wall, inlet or outlet face (it then takes that face's condition). An axis of one periodic cell (a 2D run) stays one cell thick on all levels. |
| Scaling | Acoustic: `dx` and `dt` halve per level, the lattice velocity is the same everywhere, `tau_f = 2 (tau_c - 1/2) + 1/2` (equal physical viscosity), uniform body force `/ 2` per level. Loads come back to level 0 units by `2^-(d - 1)` per level for forces and `2^-d` for torques (`d` refined axes), averaged over the substeps of one level 0 step. |
| Step | Recursive: one step of level `l`, then two of level `l + 1`. After `k` steps a level's buffer holds the post-collision populations of its state at time `k - 1`, and the pull of that buffer is its state at `k`. The parent's pull (state at `k`) is taken before its step; the child's ghosts are written with the mean of the parent's last two pulls (time `k - 1/2`) before its first substep and with the newest pull (time `k`) before its second; the parent's restriction band is rebuilt after the two substeps from the child's pull taken before the first (time `k`). Getting this half step wrong showed up as a velocity offset of a quarter of the coarse force per step in a uniformly forced box. |
| Fine ghost layer | The outer fine layer on each interface face (fine depth 0). Its post-collision populations are rebuilt every fine step from the parent's moments, interpolated with a tensor-product quadratic Lagrange stencil (3 x 3 x 3 parent cells around the nearest one, weights 5/32, 30/32, -3/32 at the +-1/4 offsets; one-sided next to a domain face, wrapped on periodic axes) and linearly in time. |
| Overlap and restriction | Parent cells at depth 0 are computed by the parent (overlap with the ghost and the first fine cell). Parent cells at depth 1 and 2 are rebuilt after each parent step from their children: density and momentum from the cubic through the 4 fine cells around the parent centre along each refined axis (weights -1/16, 9/16, 9/16, -1/16; one-sided next to a domain face), strain rate from the plain mean of the cell's own 2 x 2 x 2 children. A plain mean of the children misses the centre value by `u'' dx^2 / 32` per axis; for density and momentum in the channel test that showed up as a pressure jump at each interface and a 1 % loss of flow rate over the whole domain at H = 8, and the cubic removed it (and cut the mass drift 20 fold). The strain rate takes the mean instead (VF-49, 2026-11-30): at `tau` near 1/2 the fine level carries grid-scale fluctuations of `S`, and the cubic's negative end weights hand them to the coarse cell amplified (Lagrava et al. 2012 filter the non-equilibrium for the same reason). Where a turbulent wake leaves a fine block this put spurious momentum and energy into the coarse band: a forced jet through two interfaces at `tau` 0.5005 gained 20 % more momentum than its impulse, 75 % more over its last tenth, and the prop5 hover bench grew a recirculating ring around the rotor with 2 x the shaft work in kinetic energy, which made the thrust swing between 0.3 and 1.9 N. With the mean the jet's momentum matches its impulse within 1e-4. Two deep, because the interpolation stencil reaches depth 1 and its pull reads depth 2. Deeper parent cells keep running unread (1/16 of the block's cost). |
| Rescaled non-equilibrium | Moments of the pre-collision state (`Solver::pre_collision`, the pull the next step will collide): density, velocity `(j + F/2) / rho`, strain rate `S = -(Pi_neq + (F u + u F)/2) / (2 rho cs^2 tau)` with the cell's effective `tau`. `S` halves in lattice units from coarse to fine. The target cell's state is rebuilt as `f_eq + w_i (Q_i : Pi / (2 cs^4) - F.c_i / (2 cs^2))` with `Pi = -2 rho cs^2 tau_t S - (F u + u F)/2` and collided by the target level's own operator (`Solver::collide_cell`): the Dupuis and Chopard (2003) rescaling `f_neq_f = tau_f / (2 tau_c) f_neq_c` in regularized form (as Lagrava et al. 2012 filter it), without the `1 / (tau_c - 1)` singularity of the post-collision form, and the same code for BGK and regularized levels. |
| LES | Smagorinsky with the local cell as filter width on every level; the target's `tau_t = tau_0 + 3 sqrt(2) Cs^2 |S|` is the closed form of the solver's own quadratic, so the transferred stress matches what the target level would produce for that strain rate (`nu_t` rescales with the cell size squared). |
| Bodies | Static shapes (`add_solid`, meshes included, Bouzidi distances optional) and moving bodies (`add_body`: geometry in frame units, motion in seconds, frame lengths and rad/s, wrapped into each level's lattice time) go to the finest level whose block holds their envelope with 8 of its cells to spare (`BODY_MARGIN`) and must stay 4 cells (`NEST_MARGIN`) clear of a finer block; otherwise `crosses_interface`. The envelope follows from the bounds for fixed bodies and bodies turning about a fixed axis (`swept_envelope`, the swept cylinder of the bounding box; pass a tighter one for bodies of revolution), and must be given for translating ones. `check_interfaces` refuses any solid cell in a stencil, restriction, ghost or child cell. |
| Block rules | At least 6 parent cells per refined axis; 2 parent cells to a domain face it does not touch, 4 to an interface face of its parent; a periodic face only by spanning the whole axis; a block touching a parabolic inlet must span it. |
| Physical front | `RefinementPlan::new(size, origin, finest_dx, boxes, periodic)` (boxes coarse to fine, snapped outward to parent cells, extended to a domain face within 2 cells), `boxes_around(min, max, finest_dx, levels, margin_cells)`, `plan.cells()`, `total_cells`, `uniform_cells`, `memory_bytes` (363 bytes per cell), `plan.units(fluid, u_ref, mach)` (level 0 units and every level's `tau`), `Hierarchy::from_plan`. |
| Outputs | `force`, `torque`, `body_load`, `body_axis_torque` (level 0 units), `mass`, `momentum`, `relative_change`, `run_to_steady` over the owned cells (each point counted once, on its finest level), `sample`, `locate`, `report` (dims, cells, owned cells, `dx`, `dt`, `tau`, memory per level), `level` and `level_mut` for the solvers. `set_mass_correction(true)` holds the owned mass of a closed domain (see the limits). `Hierarchy::init` starts each level with momentum `rho u - F/2` of its own force so the velocity read is `u` on every level. |
| Determinism | Every coupling operation is a per-cell map collected in index order; sums in fixed order. |

New `Solver` hooks (additions only, `step` untouched): `pre_collision`, `collide_cell`,
`cell_populations`, `set_cell_populations`, `set_populations` (the GPU hand-over back to the
CPU), `cell_force`, `cell_coords`, `is_solid_cell`.

### Validation (2026-11-29, loaded machine, load average 600 to 1000 on 18 cores)

`cargo test --release -p viaform-fluid --test multigrid`: 7 tests in 609 s, plus the ignored
cylinder comparison (632 s).

| Test | Set-up | Result |
|---|---|---|
| Uniform states stay uniform | 24^3 periodic, three levels (blocks `[6, 18)^3` twice), regularized + Smagorinsky `Cs = 0.14`, `tau = 0.52`, 40 steps | Rest: max `|drho|` 3.6e-15, `|du|` 1.2e-15, mass change 0. Uniform flow (0.05, 0.02, -0.01): 2.2e-15, 9.2e-16, mass -1.3e-16. Same plus a body force (2e-6, -1e-6, 0): 1.9e-13 and 2.8e-13 from the expected `u0 + (k - 2^-l) g`, mass -1.8e-14 |
| Mass drift, unsteady | Decaying shear wave, 48 x 48, 24 x 24 block, 600 steps | Mass change 2.2e-7 relative (2.1e-6 with the plain-mean restriction) |
| Poiseuille across two interfaces | Periodic channel `4H x H`, regularized, `tau = 0.8`, peak 0.01, the middle half of the length refined (block spans the walls), steady to 1e-11, mass correction on | L2 velocity error: H = 8, 16, 32: uniform H 4.28e-3, 1.07e-3, 2.67e-4; uniform 2H 3.21e-3, 8.02e-4, 2.01e-4; refined 1.79e-3, 4.24e-4, 1.03e-4 (level 0 part 1.71e-3, 4.09e-4, 1.01e-4). Orders: uniform 2.00, 2.00; refined 2.08, 2.04 |
| Cylinder, near field refined (ignored test) | Schafer-Turek 2D-1 at peak inflow 0.05: D = 8 everywhere with x from 0.5 D to 5 D and z from 0.5 D to 3.6 D on a D = 16 level, against `cases::schafer_turek_2d1` at D = 16 everywhere | Uniform D = 8: cD 5.8676, cL 0.0116. Uniform D = 16: cD 5.6606, cL 0.0134 (23 232 cells, 105 000 steps, 292 s). Refined: cD 5.6661, cL 0.0136 (9 408 cells, 52 550 level 0 steps, 290 s). Refined vs fine: cD +0.10 %, cL +1.2 % (1.6e-4 absolute on a small lift). Cell updates fine / refined 3.6; wall time ratio 1.0 on this small 2D case, where the coupling (per-cell moment, interpolation and rebuild on 5 % of the cells) and the per-level thread start-up eat the gain |
| Rotating body in a refined block | Taylor-Couette, inner cylinder R1 = 6 turning (wall speed 0.01) on level 1 (block half-width 11), outer fixed R2 = 20 on level 0, 46^2 level 0 cells, against the whole domain at the fine spacing | Uniform fine torque 8.245489e-2 (-0.483 % of analytic, 7 400 fine steps); refined 8.246915e-2 (-0.466 %, 4 000 level 0 steps); refined vs fine +0.017 % |
| Bodies and interfaces | Spheres, a spinning bar and a translating sphere around a 16^3 block in a 32^3 box | A sphere across the block face, one inside the 8-cell body margin and a bar whose sweep reaches the face are refused (`crosses_interface`); a translating body without an envelope is refused (`bad_parameter`) and placed on level 1 with one; bodies well inside go to level 1 and far outside to level 0; a block on a periodic face it does not span, a block of 4 cells and a child not nested in its parent are refused |
| Physical plans | 5-inch propeller disk (127 mm, blades within 6 mm of the disk plane) in a 0.5 m cube of air, `boxes_around` with 8-cell margins, `units(AIR, 30 m/s, Mach 0.1)` | Finest 0.25 mm, 5 levels: dx0 4 mm, cells per level 1.95 M, 0.34 M, 0.97 M, 3.76 M, 17.6 M, total 24.6 M (uniform 0.25 mm would be 8.0e9), 8.9 GB, dt0 7.7e-6 s, `tau` 0.50002 to 0.50035. Finest 0.3 mm: 16.1 M cells, 5.8 GB. Finest 0.25 mm on 6 levels: 23.0 M cells, 8.4 GB. A small three-level plan with a spinning bar on level 2 runs |
| Determinism | Three levels with a rotating sphere and a static box on level 1, 12 steps | Bit-identical populations on every level at 1, 2, 5 and 16 threads |

The `tau` of the propeller plans is far too close to 1/2 for plain BGK or regularized
collision at these cell sizes: such runs need the Smagorinsky model (the eddy viscosity then
sets the effective `tau`) or a lower Mach number on the finest level. They are also far past
what one CPU node steps in reasonable time (24.6 M cells times 2^4 substeps); they size the GPU
port.

### Limits and next steps

- One block per level (nested); several blocks per level, and blocks that move with a body,
  are not done.
- Not conservative by construction (interpolation, not flux matching). In a closed box the
  density drifts linearly even in a steady flow (8e-10 of the mass per step in the H = 8
  channel), so `run_to_steady` never settles there unless `set_mass_correction(true)` adds
  the missing mass back each step as a uniform density shift (momentum unchanged). With an
  inlet or outlet the boundaries fix the density and no correction is needed. A volumetric
  (Rohde et al. 2006) or flux-corrected coupling would make it exact.
- Linear time interpolation (second order); the parent cells behind the restriction band keep
  running unread (about 6 % of the fine cost).
- The macroscopic field of each level is its state one of its own steps back, so at the same
  hierarchy step levels differ by half a fine step: a uniformly accelerated flow reads
  `u0 + (k - 2^-l) g` on level `l`. Steady results are not affected.
- Force fields, porosity and sponges are per level (`level_mut`); `Hierarchy::set_sponge`
  scales the length, other per-cell fields are not rescaled across levels.
- Thermal (D3Q7) does not know about levels yet. The GPU runs the same hierarchy
  (`GpuHierarchy`, below).

#### Device body update (`BodyUpdate::Device`)

`GpuSolver::set_body_update(BodyUpdate::Host | BodyUpdate::Device)` and
`GpuHierarchy::set_body_update` choose where the bodies are re-voxelized. `Device` is the
default and runs when every body is a mesh body (`add_mesh_body`) and there are at most 31;
otherwise the step falls back to the host path. Switching hands the owners over and rebuilds
the cell words, so the two paths can alternate. Code: `fluid/src/gpu/voxel.rs` (host half) and
`fluid/src/gpu/voxel.wgsl`; the `bodies.wgsl` kernels (covered, refill) and the step kernel are
shared with the host path, so loads, refill (`NonEquilibrium` default), Galilean and exchange
forces keep their definitions.

Design:

| Piece | Choice |
|---|---|
| Mesh on the device | Uploaded once in the lattice body frame, minus its box centre, axes permuted cyclically so that body x is the thinnest axis (the ray axis). f32 triangles with their vertex indices. Two CSR lists rebuilt from the public triangles and vertices: a 2D bin grid over body (y, z), about one triangle per bin, for the inside test; a 3D grid, about two triangles per voxel, for the link ray hits. |
| Inside test | Every cell of each body's sweep box (the host's `region_for`), one thread per cell: centre to the body frame (`A (u - p) + t`, the reference point split in high and low f32 parts), ray parity along +x through the bin's triangles with the CPU row voxeliser's exact canonical edge functions and tie rule, inside when the count of signed crossings below the point is at least 1. |
| Ties | A cell whose f32 answer could differ from the exact one goes on an ambiguous list: within `tau = 32 ulp x (R + |d| + |t| + 1)` of a projected triangle edge, a crossing within `tau (1 + slope)` of the cell centre, or a row whose crossings do not sum to zero (a leaky mesh). The host decides those cells with the body's own `contains` (the winding number of the CPU solver), so the mask is the CPU's cell for cell. |
| Pipelining | The inside test of step `n + 1` (poses at `n + 3/2`, double-buffered) is submitted before the main kernels of step `n`; the host reads its ambiguous list one step later, so the device always has a step queued. |
| Work box | One box covering every body's previous and new sweep box plus one cell, at most one period on a periodic axis. |
| Main kernels | `fix` (host decisions), `finalize` (new owner, lowest body wins, static solids never owned; covered and uncovered flags), `kinds` (cell kinds of the box, links into bodies, one pass over the neighbours with a fast path for interior cells), an exclusive prefix sum of (links, moving slots, covered, uncovered) in up to four levels, `setup` (totals, parameter records and indirect dispatch sizes), `emit` (moving slots, link records, covered and refill records in the `bodies.wgsl` formats), `links` (wall distance per link, one thread per link, Moller-Trumbore in f32 through the 3D grid, the host's clamp to [1e-3, 1] and 0.5 without a hit), then `covered`, `refill` and `unmark` by indirect dispatch, the step, and `reduce_strided` (per-body loads in a fixed 64 workgroups). |
| Refill source | The host's choice of `j1` (the old fluid link closest to the discrete wall normal) comes from a table of 2^18 solid-neighbour masks by 18 directions, ranked in f64 exactly as the host scores them, ties by increasing `q`. |
| Counts | The covered and refilled counts per body travel in the w lanes of the per-entry loads and come out of the same reduction. |
| Capacities | Links `6A + 65536`, moving slots `3A + 65536`, covered and refilled `2A + 16384` per step (`A` the mesh area in lattice units). An overflow sets a sticky flag; the host reads it two steps later, doubles the capacities and counts it in `BodyStats::overflows`. |

Validation (`tests/gpu.rs`, 2026-11-29, Apple M5 Max, load average 8 to 19 on 18 cores):

| Check | Result |
|---|---|
| Sphere r 9.3 (48 x 48 x 48, moving 0.37, -0.23, 0.11 per step and spinning 0.21 rad per step about a tilted axis), 12 poses | mask equal to the CPU in every cell, links equal, worst wall distance 7.4e-5 from the f64 hit; 0.6 ambiguous cells per step |
| Cylinder r 6.2, length 19, tumbling 0.17 rad per step and drifting, 12 poses | mask equal, links equal, wall distance within 1.6e-4; 0.2 ambiguous cells per step |
| prop5, 77 cells across, tumbling 7 degrees per step about a tilted axis, 12 poses | mask equal, links equal, wall distance within 4.9e-5; 1.5 ambiguous cells per step |
| Same three with the f32 answer kept near the surface (no host decision) | 0 cells differ on these meshes |
| prop5 spinning, 96 x 96 x 24 periodic, 300 steps (the uniform test above) | thrust 3.8e-6 and axis torque 1.8e-6 from the CPU, masks equal, covered and refilled counts equal every step |
| prop5 in the 3-level hierarchy, 160 level 0 steps | thrust 6.7e-6 and axis torque 1.4e-6 from the CPU, level 2 masks equal, counts equal every step |

The pure f32 parity gave no wrong cell on these meshes; at the 0.3 mm hover plan about 214 cells
per finest substep land on the ambiguous list and go to the host, so the resolution is what
guarantees the CPU mask, not the f32 margin.

Performance, `gpu_bench -- hier=0.5,0.3` (the hover plan below), 2026-11-29 14:04, `uptime`
load averages 10 to 18 on 18 cores during the runs:

| Finest | Body | ms / level 0 step | host ms / finest substep | 10 revolutions |
|---|---|---|---|---|
| 0.5 mm | none | 65 | | 0.2 h |
| 0.5 mm | mesh, host update | 206 | 12 | 0.5 h |
| 0.5 mm | mesh, device update | 92 | 6 (5.4 waiting for the device) | 0.2 h |
| 0.3 mm | none | 174 | | 0.7 h |
| 0.3 mm | mesh, host update | 653 | 40 | 2.8 h |
| 0.3 mm | mesh, device update | 273 | 16 (16.2 waiting) | 1.2 h |

At 0.3 mm the body costs 99 ms per level 0 step on top of the bodyless 174 (16 finest
substeps, about 6 ms each: the inside test over the 1.3 M-cell sweep box of the spinning disk
is the largest part, then the kinds and the link ray hits). The host only waits; the step is
device-bound.

Limits of the device update:

- Mesh bodies only, at most 31 per solver; other bodies use the host path.
- The tie bound is an estimate of f32 rounding (32 ulps of the coordinate magnitude), checked
  on the meshes above, not a proof; a mesh with many near-degenerate triangles may need more.
  A leaky mesh sends whole rows to the host winding number, which is slow.
- Wall distances are f32 ray hits, within about 2e-4 of the host's f64 hits.
- Link records are in box order, not the host's `(cell, q)` order, so per-body sums differ in
  the last f32 digits.
- The work box covers the whole sweep box every step (the full disk for a rotor), and the host
  still syncs once per substep for the ambiguous list (one step behind).
- A capacity overflow is seen two steps late; the loads of those steps miss the cut entries.

### Grid refinement on the GPU

`viaform_fluid::gpu::GpuHierarchy` (`fluid/src/gpu/hierarchy.rs`, kernels in
`fluid/src/gpu/couple.wgsl` and `fluid/src/gpu/levels.wgsl`) runs the whole hierarchy on the
GPU with the CPU `Hierarchy` as reference and the same API: `new`, `from_plan`, `init`,
`step`, `run`, `run_with_loads`, `run_to_steady`, `add_solid`, `add_body`, `add_mesh_body`,
`place`, `force`, `torque`, `body_load`, `body_axis_torque`, `mass`, `momentum`,
`set_mass_correction`, `report`, `memory_bytes`. No population crosses the bus during a run.

Structure: one `GpuSolver` per level on one shared `GpuContext`, plus coupling kernels that
read one level's buffers and write another's. A single buffer with level offsets was the
other option. It saves no memory traffic (every kernel touches the same bytes either way)
and it hits the storage binding limit: 19 f32 populations for 25 M cells is 1.9 GB per
population buffer, above what one binding may address on Metal. Per-level solvers also keep
the step kernel, the boundary slots and the moving bodies of the uniform backend unchanged.

| Piece | Choice |
|---|---|
| Coupling | The maps of `multigrid.rs` (moment cells, ghost stencils, restriction stencils, weights) are built on the host once and uploaded as index and weight lists. Three kernels: `moments` (pull of the pre-collision state at the listed cells, then density, velocity `(j + F/2)/rho` and strain rate, with the Smagorinsky `tau` solved from the non-equilibrium stress as on the CPU), `ghosts` (quadratic stencil in space, linear blend of the two parent time levels, strain rate halved, populations rebuilt and collided with the child's own collision) and `restrict_band` (cubic restriction of density and momentum, mean of the own children for the strain rate, doubled, rebuilt and collided with the parent's collision). The order inside a level 0 step is the CPU's (`Hierarchy::advance`), so the first step after `init` also uses `u - F/rho` for the previous time level. |
| Batching | Steps and coupling kernels of several level 0 steps go in one command buffer (up to 64 level 0 steps or 2e7 cell updates). A level with a moving body submits each of its substeps, because the body update re-voxelizes on the host and uploads the changed cells. Loads stay on the GPU in per-substep partial buffers and come back in one readback when asked for. |
| Bodies | Moving and static bodies sit on the finest level that holds their envelope with `BODY_MARGIN` cells to spare (`place`, shared with the CPU). The moment pull treats a link into a body cell as plain bounce-back, as the CPU coupling does. |
| Sums | `owned_sum` and `owned_change` reduce mass, momentum and the velocity change over the cells a level owns (one bit per cell) in workgroup partials, added in f64 on the host. The mass correction reads the mass back once per level 0 step and adds a uniform density shift (`add_density`, f32). |
| Memory | `GPU_BYTES_PER_CELL` = 177 bytes per cell before boundary slots and coupling lists; `RefinementPlan::gpu_memory_bytes` uses it, and `GpuHierarchy::memory_bytes` gives the real buffer sizes (about 20 % more on the prop5 plans, mostly moments and lists). |

Validation (2026-11-29, `cargo test --release -p viaform-fluid --features gpu --test gpu`,
Apple M5 Max, load average 23 to 107 on 18 cores):

- Uniform states (rest, uniform flow, uniformly forced box) across two levels: GPU within
  9.8e-8 of the CPU hierarchy, mass change 2e-8.
- Poiseuille across two interfaces (channel of height H on level 0, refined block across the
  middle): L2 error 1.7915e-3, 4.1827e-4 and 9.9464e-5 at H = 8, 16 and 32, order 2.10 and
  2.07. The CPU hierarchy gives 1.7917e-3 at H = 8.
- Taylor-Couette with the rotating inner cylinder as a body in a refined block, 4000 steps:
  torque 8.246887e-2 on the GPU, 8.246915e-2 on the CPU (3.4e-6 apart), both 0.47 % from the
  analytic value.
- Spinning prop5 in a 3-level hierarchy (44 x 44 x 24 periodic level 0, regularized + LES,
  324,864 cells, 1.01 M cell updates per level 0 step), 160 level 0 steps, means over the last
  80, default non-equilibrium refill on both: thrust within 8e-6 and axis torque within
  1.4e-6 of the CPU on both the generic and the mesh path, velocity fields within 7e-8, masks
  equal.
- Forced jet through two interfaces (`gpu_hierarchy_forced_jet_conserves_momentum`, VF-49,
  2026-11-30): periodic 128 x 128 x 80 level 0, blocks `[36, 92) x [36, 92) x [28, 52)` and
  `[8, 104) x [8, 104) x [16, 32)` in level 1 cells, regularized + Smagorinsky 0.14, `tau`
  0.5005 on level 2, an actuator disk of radius 20 as a volume force on level 2, 5000 level 0
  steps. Momentum gained over each 500 steps against the impulse put in: 0.9988 to 1.0009,
  1.0000 since the start, mass change 6e-7. With the cubic restriction of the strain rate it
  was 1.20 since the start and 1.75 over the last 500 steps. CPU and GPU suites rerun after the
  change: Poiseuille 1.7940e-3, 4.1882e-4, 9.9520e-5 (orders 2.10, 2.07), Taylor-Couette
  8.246881e-2 (GPU) and 8.246917e-2 (CPU), shear-wave mass drift 2.213e-7, all as before to
  within 1e-4 relative.

Performance, `gpu_bench -- hier=0.5,0.3` (prop5 hover plan: 0.5 m box, slip sides, pressure
top and bottom, 5 levels from `boxes_around(.., 4, 12.0)` around the swept disk, air, tip speed
76.8 m/s at 10,917 rpm, lattice velocity 0.1, so `tau` 0.5000 to 0.5001 and Smagorinsky 0.14
on; 3 level 0 steps after one warm-up, load average 45 to 68 on 18 cores):

| Finest | Body | Cells per level (M) | Total | GPU memory | ms / level 0 step | host ms / finest substep | simulated s / wall s | 10 revolutions |
|---|---|---|---|---|---|---|---|---|
| 0.5 mm | none | 0.25, 0.31, 0.56, 1.30, 3.15 | 5.6 M | 1.26 GB | 53 | | 1.13e-4 | 0.1 h |
| 0.5 mm | mesh path | same | 5.6 M | 1.29 GB | 244 | 15 | 2.46e-5 | 0.6 h |
| 0.3 mm | none | 1.16, 0.52, 1.17, 3.29, 10.34 | 16.5 M | 3.53 GB | 156 | | 2.31e-5 | 0.7 h |
| 0.3 mm | mesh path | same | 16.5 M | 3.63 GB | 816 | 50 | 4.42e-6 | 3.5 h |

Ten revolutions are 9,140 level 0 steps at 0.5 mm (`dt0` 6.0e-6 s) and 15,233 at 0.3 mm
(`dt0` 3.6e-6 s). Without a body the hierarchy runs at 1,200 to 1,270 MLUPS of cell updates,
against about 1,600 for one uniform `GpuSolver`, so the coupling costs about 20 %. With the
body the host update of the finest level (16 substeps per level 0 step) takes most of the
time.

Limits of the GPU hierarchy:

- The host re-voxelization bounded the body runs (816 ms per level 0 step against 156 ms
  without the body at 0.3 mm, on a loaded machine); the device update (above) brings it to
  273 ms against 174 ms in the run of 2026-11-29 14:04.
- The mass correction syncs once per level 0 step, and its shift is applied in f32.
- No thermal levels, no hand-over from a CPU hierarchy, one block per level (as on the CPU).

References for this section:

- B. Dupuis, B. Chopard, Theory and applications of an alternative lattice Boltzmann grid refinement algorithm, Phys. Rev. E 67 (2003) 066707.
- D. Lagrava, O. Malaspinas, J. Latt, B. Chopard, Advances in multi-domain lattice Boltzmann grid refinement, J. Comput. Phys. 231 (2012) 4808-4822.
- G. Eitel-Amor, M. Meinke, W. Schroder, A lattice-Boltzmann method with hierarchically refined meshes, Comput. Fluids 75 (2013) 127-139.
- M. Rohde, D. Kandhai, J. J. Derksen, H. E. A. van den Akker, A generic, mass conservative local grid refinement technique for lattice-Boltzmann schemes, Int. J. Numer. Meth. Fluids 51 (2006) 439-468.
