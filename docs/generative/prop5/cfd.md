## CFD cross-check: actuator disk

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
