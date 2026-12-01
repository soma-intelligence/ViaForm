# Firmware requests from the simulation workstream (R5)

Append only. Each item: what the sim saw, the number, what the firmware should do. The sim
calls fw-core (handkit/sim/fwloop, path dependency, no edits) and never changes it.

## 2026-11-27

1. **Spool travel limits use the wrong unit (blocks full flexion).** `r5::UnitParams`
   `spool_min` / `spool_max` are documented as spool radians, but `Muscle::step` converts them
   with `spool_max * spool_r / ratio`, the motor-radian conversion: FINGER travel is
   3.2 x 8.5 mm / 6 = 4.5 mm instead of the 22 mm of `catch::X_FULL` (27 mm at 3.2 spool rad).
   The Move target is clamped to 4.5 mm and the Impedance soft wall cuts the pull at 3.5 mm.
   fw-core's own `tests/r5_loop.rs` fails on it today: `closure_meets_r5_speed_targets`
   ("did not reach 0.022: at 0.0042 m") and `stall_pull_reaches_60n_and_respects_the_cap`
   (2.8 N). In the sim with the firmware in the loop the flexors stop pulling at 4.5 mm of
   excursion, so no grasp closes. Fix: `x = spool * spool_r` (spool rad) or store motor rad.
2. **Closed-loop units have no usable home.** WFX, WDV and PRO are antagonist cable loops
   (one spool, both directions). `State::Home` pays out at 2 N until the spool stops, which a
   closed loop never does (the antagonist strand pulls back): homing then ends on the 3 s
   timeout at an arbitrary spot, and the soft walls (`x_lo`, `x_hi`) sit on one side of it.
   The wrist needs about +-19 mm of loop travel (wrist -60 .. +68 deg on an 18 mm pulley) and
   pronation +-80 deg. Ask: an absolute index for loop units (the MT6701 is absolute over one
   motor turn, so a hall or end-of-travel bump on the joint, or a "home at mid-travel" setpoint
   from the hub with the joint held in a jig), and bidirectional travel limits around it.
3. **Joint angle sensing for the preshape.** The sim's preshape loop holds an MCP angle (the
   wrist moves the FDP path, so a fixed spool position curls the fingers as the wrist
   extends). The firmware only has spool excursion. Ask: either joint encoders in the hub
   inputs, or an excursion-to-angle map that takes the wrist angle as input (the sim can
   export the table: excursion vs MCP angle vs wrist flexion).
4. **Tendon tension estimate for the wrist feed-forward.** When the flexors fire, the finger
   tendons cross the wrist and flex it (the ball is dumped). The sim's wrist command adds the
   torque of all crossing tendons as a feed-forward (from MuJoCo's passive forces). The hub
   has every unit's `f_hat` (momentum observer) in `Status`; ask the hub's catch controller to
   add sum(f_hat_i x r_wrist_i) to the WFX and WDV setpoints' force feed-forward (the moment
   arms r_wrist_i are in docs/handkit/sim/mujoco.json once the CAD routing is frozen).
5. **Impedance gains of the catch.** The sim drives every unit in Impedance with
   k = 20 kN/m (finger preshape) and k = 150 kN/m (wrist loops, softened by the `give` factor
   at impact). With the firmware in the loop these run without faults (overcurrent trips were
   seen only when the rotor angle jumped at start, fixed on the sim side). Keep the Impedance
   path free of extra clamps on `k`.
