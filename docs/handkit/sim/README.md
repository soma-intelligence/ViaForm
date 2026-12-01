# HandKit simulation, training and software in the loop (R3 pass)

Updated 2026-11-27 (CAD pass 14, frozen) by the simulation + firmware workstream. Crate `handkit-sim`
(`handkit/sim`), built on viaform-kin, viaform-phys and viaform-mujoco, with `handkit-fw-core`
(feature `std`) for the software-in-the-loop runs. Firmware docs: `docs/handkit/firmware`.
Spec sources: `handkit/spec.json` over `handkit/SPEC.md` (SPEC 4S, R3), the CAD in
`docs/handkit/cad/assembly.json`, the simulation rules in `docs/handkit/research/design-rules.md`
(H1 to H8).

The simulated hand is the CAD hand, on a fixed stand the owner can build, and it catches with
the wrist and fingers only. There is no arm.

## Commands

All from the repo root, with `CARGO_TARGET_DIR=target/hk-sim` (add `--features mujoco` for the
MuJoCo command; the binary is `target/hk-sim/release/handkit-sim`):

| Command | Does | Output (in `docs/handkit/sim`) |
|---|---|---|
| `handkit/sim/tools/sync_cad.sh` | after any CAD change: part STLs to link-frame visual meshes and convex collision hulls, FK check against the CAD poses, MJCF export, CAD vs simulator renders | `cad_model/`, `cad_compare/`, `handkit_hand.xml`, `handkit_stand_scene.xml` |
| `handkit-sim pose` | FK of the simulator against the CAD link frames at `home` and `power_grasp` | `cad_compare/sim_*.json` |
| `handkit-sim validate` | CAD check, ROM, opposition, fingertip force, close time, actuator sweep, staircase, rebound, thermal endurance, reference parameters | `validation.json` |
| `handkit-sim train [iters pop episodes] [tuned] [name=value...]` | CEM on the 14 catch parameters | `train/policy.json`, `train/train_log.json`, `train/trained.rs`, `handkit/sim/src/trained.rs` (rebuild after) |
| `handkit-sim eval [n]` | scripted vs tuned on `n` held-out throws per ball (default 500) | `eval.json` |
| `handkit-sim sil [n]` | direct hand link vs fw-core in the loop, same throws | `sil.json` |
| `handkit-sim window [n] [radius mm ...]` | final policy against the capture window radius (default 20, 30, 40, 50 mm), same throws | `window.json` |
| `handkit-sim mujoco [n]` | phys vs MuJoCo 3.17.0, same throws | `mujoco.json` |
| `handkit-sim export` | MJCF of the hand and of the stand scene | `handkit_hand.xml`, `handkit_stand_scene.xml`, `mjcf_notes.json` |
| `handkit-sim record` | one held catch per ball and one tennis miss, 100 Hz | `episodes/*.json` |
| `handkit/sim/tools/make_preview.sh [work_dir]` | Blender render of the recorded episodes with the CAD meshes, 4x slow motion | `preview.mp4` |

Debug: `episode N [offset] [tuned|scripted] [name=value...]`, `diag N [tuned|scripted] [offset]
[name=value...]` (failure table), `cemq`, `rebound`, `wristtest`, `posetest`; environment
`HK_TRACE=1` (ball in the palm frame around contact), `HK_TRACE2=1` (wrist goals, contact
fires), `HK_STAND=away|toward` (the two palm-up layouts tried), `HK_STICK` (replan
stickiness), `HK_EP_SIL=1` (`episode` through fw-core), `HK_SIL_DBG=1` (firmware targets,
goals and torque limits every 20 ms), `HK_SIL_NO_COUPLING=1` (SIL ablation without the MCP to
PIP tendon coupling), `HK_SIL_NO_ISENSE=1`, `HK_QUIET=1`, `HK_ALLOW_STALE_CAD=1` (never used
for the numbers below).

## Model (from the CAD)

- Kinematics: the 22 CAD joints in assembly order (= fw-core `JOINT_NAMES`), origins
  `rotation_in_parent` + `origin_in_parent_m`, axes and limits from `assembly.json`, DIP = 0.75
  PIP from the CAD `coupled_to`. FK reproduces the CAD link frames to 3e-14 mm at `home` and
  7e-7 mm at `power_grasp`.
- Geometry: visual meshes are the CAD part STLs decimated per link
  (`cad_model/visual`); collision is our own convex decomposition of every printed part
  (recursive plane splitting, at most 48 vertices per hull, 405 hulls, 108 on TPU pads;
  `cad_model/collision.json`, method in `manifest.json`). Worst hull deviation 21.5 mm on the
  hollow forearm covers, 16.7 mm on the bellows (both without collision near the wrist, below),
  10 mm on the palm pad, 2 to 6 mm on finger parts (GAPS.md). Silhouette mismatch CAD export
  vs simulator: 0.24 % (home) and 0.36 % (power grasp), renders in `cad_compare/`.
- Masses: the CAD's own masses, COMs and full inertias for every link (CAD pass 14, no null
  inertia; a missing inertia now stops the build). Hand 268.6 g, forearm 1,381.1 g. The phalanx
  mass reconstruction of the first R3 run is gone.
- Contacts: TPU pads mu 1.1 (randomized x0.55 to 1.1), PETG mu 0.45; per-ball compliant
  contact. Forearm hulls within 12 mm of the wrist pin (bellows, clevis) have no collision
  (they locked the wrist, GAPS.md); the wrist range is the CAD joint limit (the stop bars).
- Servos (design-rules H3): STS3215 at 6 V, stall 1.62 N m, 4.4 rad/s, 2 A, 345:1, 4096
  counts, backlash 0.5 deg (randomized); SC09 0.226 N m on the abductions through the palm
  pushrods (ratio 1, no abduction tendons). Damping about 0.3 of critical on the wrist and the
  abductions (the first values left a +-6 deg SC09 limit cycle). Flexors: servo loop in series
  with 2 x 10 kN/m tendon strands on the 7.5 mm spool, force limit 110 N (H1 "fast" fidelity).
- Control side, as the firmware does: sheath capstan loss exp(-mu (pi/2 + |wrist flex| +
  |wrist dev|)), mu 0.10 (randomized 0.07 to 0.13); tendon budget 110 N for 2 s then 55 N;
  thermal derating from fw-core (55 to 60 C half, 65 C quarter, 70 C cut). Heating: first-order
  per servo, I^2 R with current proportional to load (SC09 6 ohm, 1 A, 8 J/K, 10 K/W; STS3215
  3 ohm, 2 A, 25 J/K, 4 K/W, fans on).

## Stand and scene

World Z up, the thrower on +X. The owner's build:

- desk top 0.75 m; aluminium base plate 200 x 150 x 8 mm clamped to its front edge;
- printed foot block 90 x 110 x 40 mm; the forearm stands upright on it (elbow end down);
- one vertical 2020 extrusion post, 300 mm, bolted to the plate along the dorsal face of the
  forearm (away from the thrower), two steel hose clamps holding the forearm to the post;
- wrist pin at 0.75 + 0.008 + 0.040 + 0.332 = 1.130 m, palm facing the thrower, nothing of the
  stand in front of the palm.

Two palm-up layouts (forearm horizontal on a post and saddle, fingers toward or away from the
thrower) were tried and caught no more (`HK_STAND`); the upright hand is the default.

## Throws and catch window

Gentle tosses from 2 to 4 m, release 0.9 to 1.5 m high, +-15 deg off axis, apex 0.15 to 0.7 m
above the higher end, about 4.5 to 7 m/s at the hand. The thrower aims at the nominal cup
(ball centre 34 mm in front of the palm pad, neutral wrist); the ball centre crosses the
vertical plane through the cup uniformly inside a disc of 50 mm radius (a 10 cm circle). The
wrist reaches about 27 mm one way and 40 mm the other across (deviation -20 to 30 deg at an
80 mm lever) and tilts the palm up to 60 deg toward a descending ball (extension).

Perception: 60 Hz, 20 to 45 ms latency, 2 to 6 mm noise, up to 25 % dropouts; EKF with drag.
Controller: wrist table over the CAD wrist range (2 deg grid), closest approach of the
predicted path to the cup, palm facing the ball; pre-shape early, close the last 30 deg at the
planned time or at the first contact, soft wrist for a short window, cradle.

## Validation (`validation.json`)

| Check | Result |
|---|---|
| Fingertip force at the firmware caps, 110 N peak (phys) | curled 11.3 / 11.4 / 11.0 / 9.6 N at (MCP, PIP) 30/30, 45/45, 20/70, 60/60 deg: **target 8 to 12 N met**; straight 5.5 N: **target 5 N met**. Statics (capstan 0.85): peak 7.7 to 13.4 N, 55 N hold 3.8 to 6.7 N |
| ROM | every joint to its CAD limits within 0.01 deg, DIP 78.75 of 80 deg (0.75 x 105) |
| Thumb opposition (IK, pad to pad) | 0.91 / 0.59 / 0.83 / 0.89 mm for index to little: all reached |
| Close time to 95 % | 284 ms from open, 120 ms for the catch's last 29 deg (10 to 90 %: 226 / 88 ms); MCP about 270 deg/s |
| Actuator sweep | slopes 1.068 / 1.246 against 1.071 / 1.25 (R^2 above 0.994) |
| Staircase (tendon tracking) | RMS 0.63 mm MCP, 0.53 mm PIP |
| Ball on the palm, 0.3 m drop | restitution tennis 0.19, foam 0.10 |
| Thermal endurance, 2,000 cycles | free open-close 25.5 C hottest (wrist_flex); 2 s peak + 2 s hold squeeze 31.3 C (index_mcp); no derating, no cutoff |
| Reference parameters | design-rules H1 to H5 table (Aero Hand Open, LEAP, DEX-EE, SO-101); Menagerie models not downloaded |

## Catch results (held-out seeds 1,000,000 to 1,000,999, 500 throws per ball, full randomization)

Success: ball still touching the hand 1.0 s after first contact, never on the floor, table or
stand, centre within 80 mm of the cup. 95 % Wilson intervals.

| Policy, engine | Foam | Tennis | Both |
|---|---|---|---|
| Scripted, phys | 1.4 % | 7.8 % | 4.6 % [3.5, 6.1] |
| **Tuned (CEM), phys** | **47.2 %** | **45.2 %** | **46.2 % [43.1, 49.3]** |
| Tuned, MuJoCo 3.17.0 | 51.6 % | 52.0 % | 51.8 % [48.7, 54.9] |
| Tuned, phys, fw-core in the loop (SIL) | 49.0 % | 44.4 % | 46.7 % [43.6, 49.8] |

**SIL now within 0.5 points of the direct hand (target 2: met). The catch targets (90 % foam,
85 % tennis) and MuJoCo within 5 points (5.6) are not met.**

### Capture window (`window.json`)

Same 1,000 held-out throws with the aim disc scaled (the ball centre crosses the plane through
the cup uniformly inside a disc of the given radius around the nominal cup), final policy,
phys:

| Window radius | Foam | Tennis | Both |
|---|---|---|---|
| 0 mm (every throw at the cup) | 53.2 % | 41.6 % | 47.4 % [44.3, 50.5] |
| 10 mm | 48.2 % | 43.6 % | 45.9 % [42.8, 49.0] |
| 20 mm | 48.8 % | 45.8 % | 47.3 % [44.2, 50.4] |
| 30 mm | 49.8 % | 44.8 % | 47.3 % [44.2, 50.4] |
| 40 mm | 46.4 % | 42.4 % | 44.4 % [41.3, 47.5] |
| 50 mm (the eval window) | 47.2 % | 45.2 % | 46.2 % [43.1, 49.3] |

The rate does not depend on the window from 0 to 50 mm (all inside one confidence interval).
The fixed stand honestly does about 46 % on these throws, whatever the aim: the wrist is not
what limits it. What does is the closure: a ball that first touches the thumb or the curled
fingers at about 5 m/s leaves in 15 to 17 ms, and the fingers need 88 ms for the last 30 deg.

Failure modes, tuned, phys (`diag 500 tuned`): foam 231 bounce (median contact 17 ms; first
touch the thumb 121, a finger 110), 33 dropped after a first hold; tennis 233 bounce (15 ms;
thumb 157, finger 76), 41 dropped. The closure fired on contact in 86 % (foam) and 94 % (tennis) of the
episodes; contact comes 10.8 ms before the predicted time (sd 10.9 ms). The diag's "planned
miss" (55 to 60 mm on catches and failures alike, also at 0 mm window) is a distance from the
cup point to the predicted path at the chosen wrist pose, which faces the palm to the ball
rather than centring the cup; it is not a reach limit.

Training: CEM 8 x 32 x 96 from the previous R3 policy on the pass-14 CAD, common random
numbers, 927 s on 18 cores. Final parameters: `train/policy.json` (also compiled in
`handkit/sim/src/trained.rs`).

### phys vs MuJoCo

Same scene exported by viaform-mujoco (DIP as joint equality, pad class condim 6, PETG condim
4), same controller and throws. MuJoCo holds 5.6 points more (paired: both 415, phys only 47,
MuJoCo only 103, neither 435; agreement 85.0 %); contact timing agrees (-9.5 vs -10.8 ms);
scripted 3.3 vs 4.6 %. Neither is a stand-in for a real catch.

### Software in the loop

fw-core's `Firmware` at 500 Hz on its three emulated Feetech buses, registers on the phys
servos, framed host bytes with USB latency, FSRs through the FSR 400 divider model, supply
current through the 0.1 V/A amplifier into the limiter. SIL 46.7 % vs direct 46.2 % (paired:
both 428, direct only 34, SIL only 39; agreement 92.7 %).

What the 14 point gap of the first R3 run was (old policy, 150 throws per ball, direct 47.7 %):

1. Hold freezing the targets (the hypothesis): not it. Making the direct hand freeze every
   target when the ramp ends changed no outcome (143 of 300 both ways): the cradle command is
   sent at t* + 90 ms, before the ramp ends (about 106 ms), so the firmware still follows it.
2. The MCP to PIP tendon coupling: most of it. The PIP (thumb IP) loop wraps the MCP pulley.
   The firmware cancelled it on the MCP target, the simulated tendon acts on the present MCP,
   so a PIP whose MCP lags (held back by the ball while closing) curled 7/6 of the lag past its
   target and pushed the ball out. Ablation with the coupling off: SIL 46.0 % vs 47.7 %,
   agreement 93 %. Fix in fw-core: the PIP goal cancels the coupling on the measured MCP
   (`Config::coupling_from_measured`, default true). With fix 3 already in: SIL 35.3 % to
   45.3 % (agreement 91.7 %).
3. A late CATCH reopening the hand: the controller refines the fire time until 10 ms before
   it, so a refinement often arrived after a contact had fired the closure, and fw-core reset
   the mode to Preshape (a second closure 40 ms later). Fix in fw-core: a CATCH within 100 ms
   of the fire time of a Catch already fired is ignored while the hand closes or holds
   (`CATCH_REFINE_US`). SIL 33.0 % to 35.3 % on its own (the ablation in 2 was run with it).

- Firmware fired the closure in all 1,000 episodes; no current limiting.
- Bus time per tick, worst: fingers 1,760 us, thumb 1,630 us, wrist 700 us of 2,000. The wrist
  takes 560 us on a steady tick (goals 140 + SYNC_READ 420); 700 us is a tick that also writes
  the two wrist torque limits (SYNC_WRITE, 14 bytes, 140 us): the Catch soft window start and
  end (and a derate or current limiter step). protocol.md section 6 lists that row; the wrist
  bus keeps its reads (the skip rule starts at 1,900 us). Nothing to fix: the board's 560 us
  figure is the steady tick, not a cap.
- Supply current peak 12.3 A mean per episode, 12.7 A worst, during the closure.

## Firmware changes from this pass

fw-core (protocol.md sections 4 and 8, `Config` defaults):

- Catch contact trigger: window 80 ms (was 250 ms), wrist load 950 per mille of the present
  wrist limit (was 800), and the wrist test only on a wrist axis within 3 deg of its goal
  (`WRIST_SETTLED_RAD`). The old values fired most simulated catches about 200 ms early on the
  wrist's own motion and gravity load.
- A CATCH refining the fire time of a Catch already fired (within `CATCH_REFINE_US`, 100 ms)
  is ignored while the hand closes or holds.
- The PIP and thumb IP goals cancel the MCP coupling on the measured MCP spool angle
  (`coupling_from_measured`).

fw-core tests: 44 pass (24 unit, 20 firmware; new: the ignored refinement, the PIP goal
taking up the measured MCP lag). fw-pico rebuilt: 57,240 bytes of flash, UF2 in
`docs/handkit/firmware/handkit-fw-pico.uf2`.

## Episode logs and preview

`episodes/tennis_catch.json`, `foam_catch.json` (held), `tennis_miss.json` (bounce): 100 Hz,
world pose of every CAD link frame (`link_names`), ball pose, the stand boxes, camera, joint
angles. `preview.mp4`: the three episodes rendered in Blender with the CAD meshes and the
stand, 4x slow motion.

## Decisions

- Upright hand on the stand, palm facing the thrower (the two palm-up layouts caught less).
- No collision on forearm hulls near the wrist; the joint limits stand for the stop bars.
- Contact trigger retuned in the firmware rather than in the simulator only.
- Numbers on the frozen pass-14 CAD (assembly sha256 7d4a6f5dd2c8), `sync_cad.sh` without
  `HK_ALLOW_STALE_CAD`.
- The SIL gap fixed in the firmware (measured-MCP coupling, refinement guard) rather than by
  degrading the direct hand to match.
- Replan stickiness (`HK_STICK`) tried, no significant gain, left at 0.

## Not verified

- No real hand, servo or ball; every number is simulated.
- The catch targets and the MuJoCo agreement (5.6 points for 5) are not met.
- The convex decomposition misses the CAD surface by up to 21.5 mm on the forearm covers.
- The measured-MCP coupling cancel assumes the MCP tendon does not stretch and that one tick
  of feedback latency is harmless; not checked on a real finger.
- The MuJoCo Menagerie models (tetheria_aero_hand_open, leap_hand) were not downloaded (owner
  go-ahead needed); the comparison is by parameter.
- Heating constants are datasheet estimates; the bench endurance run fits them.
- The camera model and the throw distribution are assumptions.
