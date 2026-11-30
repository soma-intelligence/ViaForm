# General fluid module (VF-49)

Date: 2026-11-29. Owner decision: every simulation request goes through ViaForm; a missing
capability is built as the most general module that covers it, at the precision the use case
needs. First use case: propellers in air (prop5 against the Gemfan 51466), later water.

## Goal

Any ViaForm part or STL, in any Newtonian fluid, fixed or moving, gives forces, torques, flow
fields and far-field noise, from the app on Mac and iPad and from the JSON facade.

Precision target for the first use case: hover thrust and power of 5-inch propellers within
5 % of published static bench data (UIUC propeller database), blade-passing tone within 3 dB of
a published measurement.

## Starting point

`fluid/` (`viaform-fluid`): validated D3Q19 lattice Boltzmann, regularized collision,
Smagorinsky LES, Guo forcing, halfway and Bouzidi bounce-back on primitive shapes, inlets,
outlets, slip, periodic, porosity, momentum-exchange forces, D3Q7 temperature, JSON facade.
See `docs/fluid/ENGINE.md`. Missing: moving bodies, mesh geometry, grid refinement, acoustics,
GPU, app surface.

## Pieces

| Piece | Choice | Files |
|---|---|---|
| Mesh geometry | Binary and ASCII STL, triangle BVH, inside test by generalised winding number (robust to small gaps), wall distance `q` by ray and triangle hits, so curved walls of any part use the Bouzidi rule. A `Shape::Mesh` variant with a rigid transform. | `fluid/src/mesh.rs`, `fluid/src/geometry.rs` |
| Moving rigid bodies | Prescribed rigid motion (rotation about an axis, translation, any time function). Moving-boundary interpolated bounce-back with the wall's local velocity (Bouzidi plus Ladd momentum term), refill of nodes the body uncovers by equilibrium at the extrapolated density and wall velocity (Lallemand and Luo 2003). Forces and torques by momentum exchange corrected for moving walls (Wen et al. 2014, Galilean invariant). Body re-voxelized each step through the inverse transform. | `fluid/src/motion.rs`, `fluid/src/solver.rs` |
| Grid refinement | Static nested blocks, refinement ratio 2 per level, around bodies. Rescaled non-equilibrium transfer between levels (Dupuis and Chopard 2003, Lagrava et al. 2012), time interpolation on the coarse-to-fine interface. | `fluid/src/multigrid.rs` (after moving bodies) |
| Acoustics | Ffowcs Williams and Hawkings, Farassat formulation 1A, on a solid or permeable surface sampled from the flow (pressure, density, velocity over time), retarded-time interpolation, observers at any position. Spectra, OASPL, A-weighting, and psychoacoustic annoyance (Zwicker loudness, sharpness, tonality, Fastl and Zwicker PA). | `fluid/src/acoustics.rs` |
| GPU | wgpu compute (Metal on Apple), feature `gpu`, f32 populations. Same step as the CPU (regularized and LES, halfway and Bouzidi bounce-back, faces, forces); the CPU f64 solver stays the reference and the GPU is tested against it. | `fluid/src/gpu/` |
| Facade | New ops: `run` grows bodies (mesh or primitive, motion), refinement blocks, acoustic surfaces and observers; results as time series, slices and spectra. | `fluid/src/facade.rs` |
| App | A Fluid workspace on Mac and iPad: pick part, fluid (air, water, custom rho, nu, c), motion, domain; run as a job; live slice view; results; templates (propeller bench, duct, external aero, channel). The propeller bench replaces the standalone web viewers. | `apple/`, `bridge/` |

## Compressibility and limits

Lattice Mach is set by the units (default 0.1); flows with a physical Mach number above 0.3
are flagged in results rather than reported as accurate (prop5 full throttle tip Mach 0.47).
Out of scope for now: free surface, cavitation, multiphase, combustion, non-Newtonian fluids.

## Validation (each piece before the next uses it)

- Mesh: STL sphere and cylinder against the primitives (same solid mask, `q` within 1e-6),
  sphere drag against Schiller-Naumann as for the primitive.
- Moving bodies: Taylor-Couette between concentric cylinders (inner one rotating), analytic
  torque and profile; an oscillating cylinder in fluid at rest against published force data;
  momentum balance of a body moving through a periodic box.
- Refinement: Poiseuille across a level interface (order kept), cylinder cD unchanged within
  1 % when the near field is refined instead of the whole box.
- Acoustics: analytic stationary and rotating monopole and dipole, Gutin tone of a rotating
  compact load (the prop module already checks Farassat 1A against Gutin).
- GPU: bitwise structure, values within f32 tolerance of the CPU on the validation cases.
- Use case: prop5 and 51466 meshes spinning at hover rpm, CT and CP against BEMT and UIUC data,
  tone against the prop module's FW-H.

## Order

Phase 1 in parallel: mesh, moving bodies, acoustics, GPU core. Phase 2: refinement (needs the
moving-body solver), facade. Phase 3: app Fluid workspace and propeller bench. Phase 4: the
propeller study rerun in the app, prop6 improvements from the literature review (duct, tripped
transition, annoyance objective, phase sync) using this module.

## Finding and decision, 2026-11-29: moving-wall noise

The first prop5 and Gemfan 51466 runs (0.3 mm and 0.5 mm, `docs/fluid/runs/`) give far-field
levels of 97 to 104 dB at 1 m on every FW-H surface: closed cylinder, cylinder open on the wake
side, and the blades themselves (solid surface, 90 dB, nearly all broadband). The BEMT predicts
54 dBA for prop5. Opening the wake cap made it louder, so the wake crossing the cap is not the
cause. The common source is the moving wall itself: the blade is re-voxelized each step, cells
flip between solid and fluid, each flip refills a cell and emits a pressure pulse, and the
loads jitter by about 50 % per step. That is numerical sound radiated in the lattice, which
every surface picks up.

Decision: add a partially saturated wall model for moving bodies (Noble and Torczynski 1998,
solid fraction per cell from the sub-cell overlap of the mesh, so a moving wall changes the
fraction smoothly instead of flipping cells), as `motion.wall: "psm"` beside the current
interpolated bounce-back, CPU first, then GPU. Validation: an axisymmetric rotating cylinder must
radiate nothing (noise floor at least 30 dB under today's), Taylor-Couette torque kept within
2 %, per-step load jitter of a rotating plate down by 10x, the Gutin tone of a rotating plate
within 3 dB. Until then the module reports loads (thrust, power) and flags far-field levels of
moving voxelized walls as a noise floor, not a prediction.

Result, 2026-11-29 (CPU only; numbers and method in `docs/fluid/ENGINE.md`, "Partially
saturated walls"): `motion.wall: "psm"` is in. Taylor-Couette torque -0.65 % at R2 = 32 and
-1.95 % at R2 = 16 (bounce-back +0.05 % and +0.30 %); the spinning faceted cylinder is 29.6 dB
quieter than bounce-back in the band above the facet harmonics (target 30 dB); the rotating
plate's per-step torque jitter falls 7.9x at tau 0.6 and 5.1x at tau 0.52 with LES (target
10x; 17x with the linear weighting, which shifts the mean torque by 5 to 15 %); a moving body
matches the fixed body in a stream to 0.04 %. Open: a slow mass drift out of the interior of
a rotating PSM body (torque relaxes on about 5e4 steps), thin parts of 2 to 3 cells, the GPU
port, and the Gutin tone check of a rotating plate.

Also found: hover loads keep rising for about 8 revolutions while the wake settles. The
`not_stationary` check now flags such windows, and the propeller bench averages the last 40 %.
