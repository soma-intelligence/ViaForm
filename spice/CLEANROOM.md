# Clean-room log: `spice` (viaform-spice)

Rules followed (pcb/CLEANROOM.md, RUST-ENGINES 3B.1): no GPL, LGPL or BSD-incompatible
source was opened, read or copied. The source of ngspice, Xyce, Qucs, KiCad and Berkeley
SPICE was not looked at. The implementation is new and written from the sources below.

## Task 1: first version (2026-11-27)

| Source | What it gave |
|---|---|
| Public SPICE user manuals (netlist syntax as documented for SPICE 2/3 users) | Element cards, source functions PULSE, SIN, EXP, PWL, `.model`, `.subckt`, `.param`, `.tran`, `.ac`, `.dc`, `.noise`, `.meas`, `.options` names and defaults |
| Ho, Ruehli, Brennan, "The modified nodal approach to network analysis" (1975) | MNA formulation, branch currents for voltage sources and inductors |
| Nagel, "SPICE2: A Computer Program to Simulate Semiconductor Circuits" (UCB/ERL M520, 1975) | Junction voltage limiting, critical voltage, truncation-error step control with divided differences, tolerances reltol, vntol, abstol, chgtol, trtol |
| Shichman and Hodges (1968); Meyer (1971) | MOSFET level 1 equations, gate capacitance model |
| Gummel and Poon (1970); Ebers and Moll (1954); Massobrio and Antognetti, "Semiconductor Device Modeling with SPICE" | Bipolar transport model, base charge qb, non-ideal base currents, depletion and diffusion charges |
| Textbook circuit theory (Sedra and Smith; Vlach and Singhal) | Companion models (backward Euler, trapezoidal, BDF2 with variable step), small-signal and adjoint noise analysis |
| `durability/src/schema.rs` (ViaForm's own code) | JSON schema builders and validator, copied |

Third-party crates: `serde`, `serde_json` (MIT OR Apache-2.0). The sparse LU is written
here; no solver crate is linked.
