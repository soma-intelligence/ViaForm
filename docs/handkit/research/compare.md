# Open and reference hands compared, and what HandKit takes from them (2026-11-26)

Source ids `[Sn]` are in `sources.md`. The rule ids (A1, C5, ...) refer to `design-rules.md`.
"nf" means the value was not found in the sources.

## 1. Comparison table

### 1.1 Licence and actuation

| Hand | Licence, code | Licence, CAD | Copy geometry? | DOF / actuators | Actuators, where |
|---|---|---|---|---|---|
| ORCA (ETH) [S1][S2][S4] | MIT | none found (NC claimed, unverified) | learn | 17 / 17, DIP fixed | 16 Dynamixel XC330-T288-T + 1 XC430 (wrist), forearm; v2 adds Feetech |
| LEAP v1 (CMU) [S6][S7] | MIT | CC BY-NC-SA | learn | 16 / 16 | Dynamixel XC330-M288-T, in palm and fingers (direct) |
| LEAP v2 / v2 Adv [S8][S9] | nf | nf (on request) | learn | 16 / 8 ; 21 / 17 | nf |
| DexHand V1 (TheRobotStudio) [S11] | CC BY-NC-SA 4.0 | CC BY-NC-SA 4.0 | learn | about 18 actuated (unverified) | Emax ES33xx micro servos, forearm and palm; Feetech SCS2332 x2 wrist |
| AmazingHand (Pollen) [S14] | Apache-2.0 | **CC BY 4.0** | **copy** | 8 / 8, 4 fingers | 8 Feetech SCS0009, in palm |
| InMoov / i2Hand [S17][S18] | nf | CC BY-NC 3.0 | learn | 5 to 6 / 5 to 6 | Hobby servos (HK15298, MG946R, JX PDI-6225MG), forearm |
| Yale OpenHand T / T42 / O / Q [S21][S23] | n/a | CC BY-NC 3.0 | learn | underactuated, 1 to 4 actuators | Dynamixel MX-64 or hobby servo, base |
| Brunel Hand 2.0 [S24][S25] | Apache-2.0 (ROS driver) | CC BY-SA 4.0 (unverified) | copy (SA) once confirmed | 9 / 4 | Actuonix PQ12 linear, in palm |
| e-NABLE Raptor / Phoenix [S27][S28] | n/a | NC terms | learn | body-powered | none (wrist) |
| Kwawu Arm 3.0 [S29] | n/a | **CC BY 4.0** | **copy** | body-powered | none |
| RUKA (NYU) [S32][S33] | MIT | Onshape, nf | CAD learn, sim copy | 15 / 11 | Dynamixel XM430 x3 + XL330 x8, forearm |
| RUKA-v2 [S35] | as RUKA | as RUKA | learn | + 2-DOF wrist | forearm |
| BiDexHand (Northwestern) [S36][S37] | MIT | **MIT (STEP/STL)** | **copy** | 16 / 16 | Feetech SCS009 (bus) or FT90M, forearm sleeve |
| CRAFT [S39] | announced open | nf | learn | 20 / 15 | Dynamixel XL330 x15, forearm pentagon |
| Open Parametric Hand [S40] | nf | CC BY-NC-SA 4.0 (paper) | learn | 1-piece, spring racks | external |
| Aero Hand Open (Tetheria) [S45] | nf | nf | learn (sim copy) | 16 / 7 | Feetech HLS3606M, forearm |
| Shadow Hand E [S46][S42] | sim Apache-2.0 | proprietary | sim copy | 24 / 20 | Maxon smart motor units, forearm |
| Allegro V4 [S47][S44] | sim BSD-2-Clause | proprietary | sim copy | 16 / 16 | DC motors 1:369 in the fingers |
| Inspire RH56DFX [S48][S49] | dex-urdf CC BY-NC-SA | proprietary | learn | 12 / 6 | Linear actuators + linkages, in palm |
| **HandKit R2** | | | | **22 / 18** | **13 STS3215 forearm, 5 SC09** |

### 1.2 Transmission and joints

| Hand | Transmission | Tendon | Antagonist | Joints |
|---|---|---|---|---|
| ORCA | Tendons, PTFE on non-linear paths | 0.4 mm braided nylon | Closed loop, ratchet spool | Pins + bearings in pop-out arc grooves |
| LEAP v1 | Direct drive | none | n/a | Motor bearings + Robotis brackets |
| LEAP v2 / v2 Adv | Single tendon per finger; TPU soft joints | nf | Elastic (TPU) | Multi-material soft joints |
| DexHand V1 | Tendons | Sufix 832 80 lb; kite line 0.8 mm | nf (springs, unverified) | 2 mm steel pins, 6x10x3 bearings |
| AmazingHand | Ball-link rods, parallel | none | n/a | Ball joints, printed links |
| InMoov / i2Hand | Tendons, PTFE 1.5 x 2.5 on i2Hand | 200 lb braid | Closed loop on horn (InMoov); springs (i2Hand) | 3 mm bolts or filament pegs |
| Yale OpenHand | Underactuated tendon, pulley tree | Spectra braid | Flexure or torsion spring | Cast urethane flexures, or 1/4 in reamed pins |
| Brunel Hand 2.0 | Tendons | "Black Velvet" line | Springs + urethane | 3 x 10 mm dowels |
| e-NABLE Raptor / Phoenix | Wrist-driven cords | 80 lb Spectra / Dyneema | Elastic cord | Printed snap pins, Chicago screws (older) |
| Kwawu Arm 3.0 | Cords | as e-NABLE | Elastic | printed |
| RUKA | Tendons, PTFE in palm | 200 lb braid | Springs | Dowels + heat-set inserts |
| RUKA-v2 | + tendons through wrist bore | as RUKA | Springs; abduction 1 tendon + spring | as RUKA |
| BiDexHand | N-loop tendons in 3 mm PTFE | 40 lb DuraBraid | Closed loop + spring tensioner | Sleeve bearings on shoulder screws; DIP anti-parallelogram |
| CRAFT | Tendons over dowels | Braided line | Elastic bands; ratchet spool | TPU rolling contact, snap-fit MCP |
| Open Parametric Hand | Tendons | Nylon | Spring racks | PP flexure rolling joints |
| Aero Hand Open | Cables, 9 mm spool, 1.7 to 4.5 mm pulleys | Cable rated 680 N | Springs (tendon springs) | Pins; PIP-DIP coupling cable |
| Shadow Hand E | Tendon pairs | Proprietary | Closed loop with tendon force sensors | Pins; J0 coupling |
| Allegro V4 | Direct gear | none | n/a | Geared joints |
| Inspire RH56DFX | Linkages | none | n/a | Linkages |
| **HandKit R2** | **Tendons, Bowden through wrist** | **0.5 mm UHMWPE 445 N** | **Closed loop** | **3 mm pins** |

### 1.3 Performance, printing and simulation model

| Hand | Mass | Force reported | Print | Sim model (licence) |
|---|---|---|---|---|
| ORCA | 1.2 to 1.3 kg | Index 19.6 N payload; 4 fingers 103 N | PLA + Dragon Skin skin | MJCF + URDF, joint-driven (MIT) |
| LEAP v1 | 595 g | Pull-out 19.5 N, 8 rad/s | PLA, NinjaFlex tips | Menagerie (MIT) |
| LEAP v2 / v2 Adv | nf | nf | TPU + PLA | nf |
| DexHand V1 | nf | nf | PLA, PETG, CF nylon; 0.6 mm nozzle, 0.4 mm layers | URDF, licence unnamed |
| AmazingHand | 400 g | nf | PLA HS 80 to 100 %; Filaflex 82A shells | community only |
| InMoov / i2Hand | nf | nf | 30 % infill, 1.5 to 2 mm walls | none |
| Yale OpenHand | nf | nf | ABS + cast urethane | none |
| Brunel Hand 2.0 | nf | nf | nf | none |
| e-NABLE Raptor / Phoenix | light | n/a | PLA | none |
| Kwawu Arm 3.0 | light | n/a | PLA | none |
| RUKA | nf | Pinch 2.7 N; payload 6 kg | PLA 0.12 mm, pulleys at 100 % | MuJoCo XML (MIT) |
| RUKA-v2 | nf | 5 h at 47 C peak | as RUKA | as RUKA |
| BiDexHand | nf | Tip 2.1 N; hook 4.5 kg | SLA better than FDM | none |
| CRAFT | 800 g | Pull-out 15.3 N | PLA + TPU | URDF + MJCF |
| Open Parametric Hand | nf | Hold about 80 N | Polypropylene, one piece | none |
| Aero Hand Open | 374 g | Tip about 12 N, 1.2 Hz, more than 400k cycles | nf | Menagerie, spatial tendons (Apache-2.0) |
| Shadow Hand E | 4.3 kg with forearm | 4 kg power grasp; 1 Hz full range | n/a | Menagerie (Apache-2.0) |
| Allegro V4 | about 1.1 to 1.2 kg (unverified) | 0.7 N m per joint | n/a | Menagerie (BSD-2-Clause) |
| Inspire RH56DFX | 540 g | Thumb 15 N, fingers 10 N, 260 deg/s | n/a | Correll model, licence nf |
| **HandKit R2** | **hand about 0.5 kg + forearm (est.)** | **target 8 to 12 N** | **PETG + TPU 95A** | **own MJCF (handkit_hand.xml)** |

### 1.4 Failure points reported

| Hand | Failures |
|---|---|
| ORCA | Skin wear at 2 to 4k cycles; sensor wires broke at 4.5 to 7k; slack; heat (fans needed) |
| LEAP v1 | Overload errors at high current limits |
| LEAP v2 / v2 Adv | Tendon slippage, re-align needed |
| DexHand V1 | Routing still under revision; interference issues |
| AmazingHand | Angles drift from print tolerance; servo damage on hard grasps |
| InMoov / i2Hand | Knots slip on flat faces; wrist rotation retensions fingers; thin line cuts plastic |
| Yale OpenHand | nf |
| Brunel Hand 2.0 | nf |
| e-NABLE Raptor / Phoenix | Wrong cord tension is the most common error; rubber bands fail in heat; pin fit |
| Kwawu Arm 3.0 | nf |
| RUKA | Plastic gears wear; MCP impact damage; heat |
| BiDexHand | Backlash; PTFE preload friction |
| Aero Hand Open | No cable failure in more than 400k cycles |
| Inspire RH56DFX | Force overshoot up to 1618 % at speed |

### 1.5 Where HandKit stands

- HandKit has the most actuated DOF of any home-buildable hand in the table (18 actuators, 22 DOF).
- It is the only hand in the table with both a powered 2-DOF wrist and a powered DIP coupling.
- It is the only one with STS3215-class torque on every flexion joint.
- The nearest hands in architecture are ORCA (forearm, closed-loop tendons, ratchet spools),
  BiDex (Feetech bus servos, N-loop pull-pull in PTFE) and Aero Hand Open (Feetech, cables, a
  validated MuJoCo model).

## 2. What HandKit should copy, adapt, avoid

### Copy (licence allows, or the idea is a generic engineering practice)

**From permissively licensed projects:**
- **AmazingHand (CC BY 4.0):** the ball-link pushrod drive from palm servos. Reuse it for the 4
  finger abductions and the thumb CMC abduction driven by SC09 in the palm. Keep the attribution
  in the CAD README. [S14]
- **BiDexHand (MIT):** the closed N-loop tendon in PTFE, the spring-loaded tensioner idea and the
  shoulder-screw plus flanged-sleeve joints. These are the closest working Feetech tendon hand
  details. [S36][S37]
- **Aero Hand Open model (Apache-2.0):** the MJCF tendon pattern (spatial tendons on wrap
  cylinders with sidesites, position actuators on tendon length) and its 7-step validation
  protocol. [S45]
- **Shadow DEX-EE model (Apache-2.0):** separate soft and hard contact classes. [S43]
- **SO-101 MJCF (Apache-2.0):** the STS3215 joint parameters as a starting reference. [S54]

**Ideas copied from projects whose files we will not copy:**
- From ORCA: tendons only on steel or PTFE, tendons routed through the joint axes,
  seconds-long re-tensioning, pop-out joints, stall-based calibration, forearm fans. [S1]
- From Yale: tendon holes tangent to steel pins, and the reamed press-and-slip pin fit
  discipline. [S23]

### Adapt

- **ORCA ratchet spool to a face-spline two-drum spool on the STS3215 horn.** This adds the
  extensor drum that ORCA's single ratchet does not show (C13).
- **Bowden-hand spring-wrapped PTFE to HandKit's 1 x 2 mm PTFE in a 2.0 / 3.2 mm steel coil.** The
  fallback is bicycle shift housing (C5).
- **RUKA-v2 wrist bore to a hollow gimbal wrist with a 22 mm bore** for the sheath bundle (C7).
- **Shadow J0 coupling to a kinematic 0.75 DIP coupling.** In hardware it is a crossed closed
  loop; in the sim it is a joint equality (C14, H2).
- **e-NABLE and InMoov termination practice to a capstan wrap on a steel pin plus a knot in a
  pocket plus glue (C3).** Knots alone give too little margin at 110 N.
- **LEAP current limiting to a two-level tendon cap:** 110 N peak and 55 N sustained, plus
  temperature derating (C2, D3).

### Avoid

- **Spring or elastic return on the flexion joints.** It costs grip and catching speed, and
  rubber fails in heat [S28][S129]. The exception is that small return springs inside the
  tensioner are fine.
- **Bare PTFE as a Bowden sheath between two fixed stops.** It shortens about 9 % at 110 N (C5).
- **Tendons rubbing printed plastic, or knots bearing on flat faces** [S19][S1].
- **Free tendons across the wrist** (InMoov) [S19].
- **Lines thinner than 0.4 mm or made of nylon monofilament** [S18][S19].
- **Silicone skins with an air gap over the FSRs** (ORCA's threshold drifted to 6.4 N) [S1].
- **Solid-core or thin wires across joints without a service loop** [S1].
- **Copying any geometry from LEAP, DexHand, InMoov, Yale, Raptor or Phoenix.** All are NC
  licences; ORCA's CAD has no licence found.
- **Plastic-geared servos on high-load joints** (RUKA) [S33]. The STS3215 has copper gears [S57].

## 3. Recommended mechanism per joint

| Joint | Actuator and location | Transmission | Joint construction | Notes |
|---|---|---|---|---|
| Wrist flexion | STS3215, forearm | Direct horn or short 4-bar | Hollow gimbal ring, 693ZZ bearings (3 x 8 x 4) on 3 mm pins | 22 mm bore for the sheath bundle (C7) |
| Wrist deviation | STS3215, forearm | Short linkage | Same gimbal, second axis | Axes intersect at the bundle centre |
| Finger abduction (index, ring, little, middle) | **SC09 in the palm** (SPEC CHANGE, D6) | Ball-link pushrod to an MCP yoke (AmazingHand style) | Vertical 3 mm pin, bronze sleeve | Removes 8 tendons from the wrist |
| Finger MCP flexion | STS3215, forearm | Closed-loop tendon pair, 7 mm pulley fixed to the PP | Horizontal 3 mm pin distal of the abduction yoke; flanged bronze sleeve; pop-out C-lug (B7) | PIP loop crosses on 3.5 mm idlers (C12) |
| Finger PIP flexion | STS3215, forearm | Closed-loop tendon pair, 6 mm pulley fixed to the MP; tendons pass the abduction axis through a slot on the axis | 3 mm pin, press in PP, slip in MP (B5) | Firmware cancels the MCP coupling |
| Finger DIP | coupled | Crossed closed coupling loop, 4.5 mm on PP side / 6 mm on DP side, set-screw tension | 3 mm pin | Fallback: printed 4-bar (BiDex style) |
| Thumb CMC flexion | STS3215, forearm | Closed-loop tendon pair, 7 mm pulley | Bearing pair (MR63), axis in the palm base | First axis of the skewed pair (A6) |
| Thumb CMC abduction | **SC09 in the thenar palm** (SPEC CHANGE) | Direct horn or short pushrod | Second axis, 5 to 9 mm distal, 60 to 80 deg to the first | CMC flexion tendons pass on this axis |
| Thumb MCP | STS3215, forearm | Closed-loop tendon pair, 7 mm | 3 mm pin, bronze sleeve | Axis at 87 % of the metacarpal (A7) |
| Thumb IP | STS3215, forearm | Closed-loop tendon pair, 6 mm | 3 mm pin, tilted about 7 deg | Pad rolls toward the fingers |

## 4. Forearm servo bank with Bowden tendons, or actuators in the palm?

**Verdict: keep the STS3215 flexor bank in the forearm with Bowden tendons. Move only the five
low-load SC09 abduction servos into the palm.**

**Why the flexors stay in the forearm:**
- *Human size and look.*
  - One STS3215 is 39 cm3 and 55 g; the human-size palm is about 240 cm3 in total (calc).
  - Putting even the 8 finger flexors in the palm would need 312 cm3 (calc). The hand would grow
    like LEAP v1, which is 30 % larger than a human hand with smaller XC330 motors [S6].
  - The forearm is the one place SPEC R2 already lets grow.
- *Strength.* 8 to 12 N tips need STS3215-class torque on every flexion joint. ORCA, RUKA,
  CRAFT, Shadow and Aero all put the strong motors in the forearm and reach 12 to 20 N
  [S1][S33][S39][S45][S46].
- *Light hand, fast catch.* The hand stays near 0.5 kg (estimate). The wrist servos then move a
  light distal mass.
- *Reliability.*
  - Forearm servos can be fanned and swapped.
  - ORCA's and RUKA's endurance runs needed exactly that cooling [S1][S33].
  - Palm servos would sit in a sealed shell next to the pads.

**Why the abductions go into the palm:**
- They need little torque. The SC09 is small (23 x 12 x 25.5 mm, 13 g).
- AmazingHand proves SCS0009-class servos work in a palm [S14].
- It cuts the tendon count through the wrist from 32 to 22.
- It removes abduction-tension changes caused by friction.
- It frees forearm room for fans.
- Thumb CMC abduction sits in the thenar eminence, which is the thickest part of the palm.

**What the forearm bank costs, and the rule that pays for it:**

| Cost | Rule |
|---|---|
| Sheath friction, about 29 % estimated | C10: measure it, keep the bend angles low |
| Sheath compression | C5: spring-wrapped PTFE |
| Tensioning maintenance | C13: face-spline spools + barrel adjusters |
| A bigger forearm | Accepted in R2 |

## 5. Owner goals check

| Goal | How the recommendation serves it |
|---|---|
| Human size and look | Palm and fingers keep the SPEC dimensions. Only the SC09s enter the palm, in the metacarpal gaps and the thenar. Shells carry no screws on the back (E3, G1 to G3). |
| Home build | Every fit comes from a printed coupon and a drill (B1, B2). Re-tensioning needs no disassembly (C13). |
| Amazon / Micro Center parts | Everything is sold there: STS3215, SC09, Dyneema 100 lb braid, PTFE 1 x 2, 3 mm dowels, MR63 / 693 bearings, flanged bronze sleeves 3 x 5, CNC Kitchen-class inserts, N52 6 x 2 magnets, FSR 400, 40 / 50 mm fans, bicycle barrel adjusters and shift housing. The steel coil for the sheaths is the one item to source carefully (C5). |
| Full human ROM | SPEC ranges sit inside the human norms (A4). The skewed thumb CMC gives opposition (A6). The fixed palm arch helps the cup (A5). |
| Strong and light | Peak 110 N / sustained 55 N tendon caps (C2). Lugs and pins sized for factor 2 to 3 (B4, E4). Bearings only where the moments are high. |
| Reliable | Capstan terminations (C3), no plastic rubbing (C6), cooled and derated servos (D3), pop-out MCP (B7), consumable pads (G4), validation protocol (H7). |
