# HandKit: a human-size robotic hand you print and build at home

HandKit is the end-to-end test of ViaForm: a five-finger robotic hand designed, grown,
simulated, wired and programmed with ViaForm's own engines (SolidCraft, generative, kin, phys,
MuJoCo backend, PCB), then rendered and documented. This file is the shared contract. Every
workstream reads it; a change to a number here is made here first, then in the code.

Machine-readable copy of the numbers: `handkit/spec.json` (owned by the CAD workstream, which
writes it from the constants in `handkit/cad`). Until it exists, this file is the reference.

## 1. Goals (owner's words, condensed)

- Human dimensions, human shapes, human range of motion. Looks like a Figure AI hand
  (Figure 02/03): sleek dark shells, soft grey fingertip pads, clean seams, no visible screws on
  the back of the hand.
- Printable at home in plastic (PLA+/PETG for structure, TPU 95A for pads and skins) on a
  256 x 256 mm bed printer (Bambu Lab class). No support where avoidable; supports allowed only on
  faces that are hidden.
- Every bought part on Amazon or Micro Center, common hardware only.
- Lightest structure for the strength needed: structural cores grown by ViaForm's generative
  design (`viaform-generative`), outer dorsal shells with a Voronoi lattice texture.
- Fully simulated and controllable: physics model, training to catch a ball in flight, firmware
  run in the loop against the simulation before it goes on the board.
- Deliverables: CAD assembly (STEP + per-part STL/3MF), PCB (KiCad board + Gerbers + BOM + pick
  and place), simulation + trained policy, firmware, assembly plan, PCB assembly plan, Voronoi
  texture, photorealistic render, all under `docs/handkit/`.

## 2. Size (50th percentile adult male, Buchholz 1992 segment ratios)

Hand length HL = 190 mm (wrist crease to middle fingertip), breadth 86 mm at the knuckles,
thickness 28 mm at the palm, 18 to 20 mm at the fingers.

Joint-centre segment lengths, mm (MC = metacarpal, PP/MP/DP = proximal, middle, distal phalanx;
DP is joint to tip, pad included):

| Digit | MC | PP | MP | DP | Width at PIP |
|---|---|---|---|---|---|
| Thumb | 47.7 (CMC to MCP) | 37.2 | - | 30.0 | 22 |
| Index | 71.1 | 50.4 | 27.2 | 22.4 | 20 |
| Middle | 70.9 | 52.6 | 32.3 | 24.5 | 20 |
| Ring | 63.8 | 49.2 | 31.4 | 23.3 | 19 |
| Little | 56.1 | 39.1 | 22.2 | 20.7 | 17 |

MCP knuckle line is an arc (middle most distal, little 14 mm back from middle). Thumb CMC sits
at the radial base of the palm, 25 mm palmar of the palm mid-plane, its axis 40 deg from the
palm plane at rest (opposition possible: thumb tip must reach every fingertip pad).

## 3. Joints and range of motion (degrees, 0 = straight, + = flexion / ulnar / abduction away from middle)

| Joint | Range | Drive |
|---|---|---|
| Wrist flexion | -60 .. +70 | servo W1 |
| Wrist deviation | -20 (radial) .. +30 (ulnar) | servo W2 |
| Finger MCP abduction (index, ring, little) | -15 .. +15 | servo per finger |
| Middle MCP abduction | -10 .. +10 | servo |
| Finger MCP flexion | -10 .. +90 | servo per finger |
| Finger PIP flexion | 0 .. +105 | servo per finger |
| Finger DIP flexion | 0 .. +80 | coupled to PIP, DIP = 0.75 PIP (tendon linkage) |
| Thumb CMC flexion | -15 .. +50 | servo |
| Thumb CMC abduction | 0 .. +70 | servo |
| Thumb MCP flexion | -10 .. +60 | servo |
| Thumb IP flexion | -10 .. +80 | servo |

22 joints: 18 driven by their own servo, 4 DIP coupled to their PIP.

Actuator count: fingers 4 x 3 (abduction, MCP, PIP) = 12, thumb 4, wrist 2: **18 actuators,
22 DOF**.

## 4S. Revision R3 (2026-11-26, lead): rules from open-source hands

Source: docs/handkit/research/design-rules.md (rule ids in brackets) and compare.md. R3 overrides
R2 where they differ.

- The 5 SC09 move into the palm (4 finger abductions by ball-link pushrods to the MCP yoke, as in
  AmazingHand; thumb CMC abduction in the thenar). Tendons through the wrist drop from 32 to 22.
  The 13 STS3215 stay in the forearm.
- Sheaths: PTFE 1 x 2 mm inside a close-wound steel spring 2.0 / 3.2 mm (or 4 mm shift housing),
  fixed at a forearm plate and a palm plate, bend radius >= 15 mm, >= 20 mm through the wrist
  sweep [C4, C5, C7].
- Wrist: hollow gimbal, 22 mm bore for the sheaths, on 693ZZ bearings [C8].
- Tendon ends: 3 turns round a 3 mm steel pin, then a figure-8 or double uni knot in a pocket with
  CA glue [C3]. No tendon slides on printed plastic: steel pins, PTFE or pulleys only [C6].
- Force caps: 110 N peak for <= 2 s, 55 N sustained hold [C2]. Firmware also derates on servo
  temperature: half cap at 60 C, hold cap at 65 C (servo cuts at 70 C) [D3].
- Joints: MCP closed-loop pair on 7 mm pulleys with equal 3.5 mm idlers on the abduction axis,
  bronze sleeves 3 x 5 x 4; PIP 6 mm; DIP crossed loop 4.5 / 6 mm (fallback printed 4-bar); thumb
  CMC two skewed axes 5 to 9 mm apart at 60 to 80 deg, IP pin tilted 7 deg [C12, B6].
- Tensioner: two-drum spool with a 24-tooth face spline and a barrel adjuster at each stop,
  >= 8 mm take-up [C13].
- FDM: press holes modelled 3.00 mm and slip holes 3.30 mm, then drilled 2.9 / 3.1 mm; pin axes
  printed vertical, phalanges on their side; lugs >= 3 mm per side, bosses >= 9 mm, 100 % infill
  at joints; M3 insert hole 4.0 mm, M2 3.2 mm, depth insert + 1 mm; ISO 4762 screws; no screws on
  the back of the hand; a printed test coupon ships first in the plates [B1 to B4, E1, E2].
- Cooling: two 40 to 50 mm 5 V fans in the servo bay.
- Speed: about 270 deg/s at the MCP; the catch pre-shapes early and closes only the last 30 to
  40 deg.

## 4R. Revision R2 (2026-11-26, lead): stronger flexors

The first simulation pass gave 2.4 to 2.7 N at the fingertip (target 8 to 12 N) and a catch rate
of 42 %; most drops are the ball slipping out of a weak hold. R2 overrides section 4 and 5 where
they differ:

- Flexion servos: 11 x Feetech STS3215, 7.4 V version (Amazon B0G2576KKN), run at 6 V (about
  15 kg cm stall there, magnetic encoder, 45.2 x 24.7 x 35 mm, 55 g): index, middle, ring, little
  MCP and PIP (8), thumb CMC flexion, MCP and IP (3).
- SC09 stays on the low-load axes only: 4 finger abductions and thumb CMC abduction (5).
- Wrist: 2 x STS3215 as before. Total 13 STS3215 + 5 SC09 = 18 actuators. Servo ids unchanged.
- Tendons: braided UHMWPE (Dyneema) 0.5 mm, 100 lb (445 N). Firmware caps the pulled tendon at
  110 N (safety factor 2 on a knotted termination at about 50 %), antagonist pretension 10 N.
- Joint pulley radii: MCP 7 mm, PIP 6 mm, DIP coupling pulley 4.5 mm (DIP = 0.75 PIP). Spools
  7.5 mm radius on the STS3215 horn.
- Supply: 6 V 20 A (one supply, or two 10 A supplies on split rails: flexors, and the rest).
  Firmware total-current cap 16 A, fuse sized to it.
- Targets: fingertip force 8 to 12 N in a curled grasp, at least 5 N straight; catch success at
  least 90 % on the foam ball and 85 % on the tennis ball on held-out throws in phys, MuJoCo within
  5 points.
- The forearm grows to hold 13 STS3215 (bulkier than a human forearm, like research hands); the
  hand itself keeps human size.

## 4. Actuation (bought parts, to be confirmed on Amazon by the electronics workstream)

- Fingers and thumb: 16 x Feetech SCS0009 class serial bus servo (Waveshare "SC09", 23.2 x 12.0
  x 25.5 mm, 13.2 g (Feetech sheet), 4.0 to 7.4 V, 2.3 kg cm stall at 6 V, 1.0 A stall, potentiometer feedback (wears, about 100k cycles), 300 deg, half-duplex TTL bus, position,
  load and voltage feedback). Mounted in two rows in the forearm.
- Wrist: 2 x Feetech STS3215 bus servo, the 7.4 V version (Amazon B0G2576KKN; the 12 V version
  gives about half its torque at 6 V), magnetic encoder, in the forearm, driving the wrist through a short linkage
  or direct horn.
- Each finger servo turns a two-groove spool, radius 7.5 mm: one groove pulls the flexor, the
  other releases the extensor (closed loop). Tendons: braided PE line 0.4 mm (about 36 kg / 80 lb),
  in PTFE tube sheaths 1 mm ID / 2 mm OD through the wrist (Bowden), terminated in the phalanx
  by a knot in a printed pocket. Joint pulleys of constant radius 5 mm on both sides so the loop
  length stays constant.
- Spool pull at stall: 2.3 kg cm / 0.75 cm = 30 N. Current limit in firmware keeps the pull at
  or under 25 N.
- Joints: 3 mm hardened steel dowel pins (kit on Amazon), PLA/PETG bushings, or M3 shoulder
  screws where a pin cannot be pressed. Wrist on two 3 mm pins in a printed cross.
- Fingertip pads: TPU 95A, printed. Fingertip contact sensing: 5 x FSR 400 (Interlink class,
  Amazon) under the pads, or servo load feedback if the electronics workstream finds FSRs a poor
  fit; record the decision.

## 5. Electronics

- Controller: Raspberry Pi Pico 2 (RP2350, Micro Center and Amazon), socketed on the HandKit
  carrier board.
- Power: one 6 V 10 A DC supply (barrel or screw terminal) feeds every servo; a 5 V buck module
  feeds the Pico (VSYS). Reverse polarity protection, bulk capacitance, a fuse, a power switch.
- Servo buses: three half-duplex TTL buses through a 74HC126 at 3.3 V, 1 Mbps: fingers GP0/1/2
  (UART0, TX, RX, direction), thumb GP7/8/9, wrist GP10/11/12. Each servo gets feedback at 250 to
  500 Hz.
- Current: a full squeeze draws 12.6 A, a firm grasp 8.5 A. The firmware caps the total near 8 A
  (6 A without the clip heatsink on the IRF4905 reverse-polarity MOSFET). Supply leads 16 AWG.
  Current sense: MCP6002 on a 5 mOhm shunt.
- Sensors: 5 FSR inputs (ADC through a 4051-class mux or the Pico's 3 ADC plus a mux), bus
  current sense, supply voltage sense.
- Host link: USB (Pico) carrying the HandKit protocol (see firmware).

## 6. Coordinates and names

Units in CAD: mm, deg. Units in kin/phys: m, rad, SI. Right hand. Frame origin at the wrist
joint centre; +Z along the middle finger (distal), +Y to the back of the hand (dorsal), +X toward
the thumb side (radial). Joint names: `wrist_flex`, `wrist_dev`, `<digit>_abd`, `<digit>_mcp`,
`<digit>_pip`, `<digit>_dip` with digit in `index middle ring little`; thumb: `thumb_cmc_flex`,
`thumb_cmc_abd`, `thumb_mcp`, `thumb_ip`. Servo ids on the bus: 1..16 in that order (index abd,
mcp, pip, middle ..., little ..., thumb cmc_flex, cmc_abd, mcp, ip), 17 wrist_flex, 18 wrist_dev.

## 7. Workstreams and ownership (one writer per folder)

| Workstream | Code | Output |
|---|---|---|
| CAD + generative + Voronoi + assembly plan | `handkit/cad` | `docs/handkit/cad`, `docs/handkit/assembly`, `handkit/spec.json` |
| Electronics: BOM, PCB, PCB assembly | `handkit/pcb` | `docs/handkit/pcb`, `docs/handkit/bom` |
| Simulation + ball-catch training + firmware | `handkit/sim`, `handkit/fw-core`, `handkit/fw-pico` (outside the workspace) | `docs/handkit/sim`, `docs/handkit/firmware` |
| Photoreal render | `handkit/render` (Blender scripts) | `docs/handkit/render` |
| App tests on Mac, iPad, iPhone | ViaForm apps | `docs/handkit/app` |

Rules for every workstream: never modify `engines/` (submodules). Never touch `apple/`, `core/`,
`bridge/` or another workstream's folder; if the engine lacks something, write it in your own
crate and record the gap in `docs/handkit/GAPS.md` (append only, one line per gap, prefixed with
your workstream). No em dash anywhere. No git commit, no git add -A, no worktree. Write a
`README.md` in your `docs/handkit/<area>` folder stating what was produced, how to rebuild it, and
what was verified with which numbers, and what was not verified.
