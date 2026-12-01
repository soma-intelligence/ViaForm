# HandKit R5 electronics and actuator review

Independent review, 2026-11-27, of the electronics workstream's R5 output (SPEC section 4T):
`handkit/actuator.json`, `docs/handkit/bom/*`, `docs/handkit/pcb/md/*`, `handkit/pcb/src/md*.rs`,
`handkit/pcb/tools/actuator.py`, `handkit/pcb/tools/bom_r5.py`, `handkit/fw-core`. That
workstream was still editing while this review ran: `md.rs` and `actuator.json` changed at
09:49 to 09:51, after the published board outputs in `docs/handkit/pcb/md` (09:32 power, 09:45
logic). Where the two differ, both are named.

Nothing was built or measured. Vendor numbers were read on the vendor or distributor pages on
the date above. The calculations are in this file, so they can be rerun.

## Summary

| # | Severity | Finding |
|---|---|---|
| 1 | Blocking | Regenerative braking pumps the 12 V bus far above the PSU OVP, the DRV8300 GVDD limit and the 30 V MOSFETs. There is no bus clamp, no brake chopper and no bulk capacitance |
| 2 | Blocking | The supply cannot feed a simultaneous fast closure: about 13 A DC per unit at the end of the acceleration, 5 units = about 66 A, from a 29 A supply |
| 3 | Blocking | The published JLCPCB BOMs give wrong LCSC codes: a resistor for the DRV8300, a battery holder for the shunts, a logic latch for the INA181, a Schottky for the TVS and a 22k resistor for the NTC. The NTC code is still wrong in the source |
| 4 | Blocking | Forearm fit: the real driver is two stacked discs (about 12.5 mm, not 6 mm), so the unit is about 53 mm long and only 9 fit with 1 mm gaps. With room for the R3 4 mm sheaths, 8 fit. 11 are needed |
| 5 | Blocking | Firmware tests: 70 passed, 3 failed, 1 ignored. The R5 loop does not reach full flexion and overshoots the force cap (138.7 N) |
| 6 | High | Fingertip 8 to 12 N is met only for 0.5 s and never reaches 12 N. The hold is about 4 N |
| 7 | High | Heat: about 45 W in a closed forearm with every flexor at the 12 A "continuous" rating. The driver discs reach about +100 K in still air. The logic disc is bolted to the hottest part (motor base) and the RP2350 is rated for 85 C |
| 8 | High | No per-unit fusing. The 30 A ATC fuse sits above the 29 A supply's own limit, so it never protects the unit leads or the 28 AWG ribbon |
| 9 | High | Ground loop: motor return current shares the 28 AWG ribbon ground with the unit power leads |
| 10 | Medium | Motor source not allowed by SPEC (iFlight store, GetFPV). No Amazon, Micro Center or DigiKey listing was found. The shaft is solid, while SPEC prefers a hollow shaft |
| 11 | Medium | The wrist pulley (18 mm radius) does not fit the 60 x 40 mm wrist |
| 12 | Medium | Encoder stack-up: a 3.5 mm standoff cannot hold a 1.75 mm chip, a 2.5 mm magnet and a 1 to 2 mm gap |
| 13 | Medium | Speed targets depend on an estimated rotor inertia. At 2 x the estimate, the last 40 deg takes 30.6 ms and misses the target |
| 14 | Low | Doc and part mismatches (gate driver package in old outputs, crystal load, R27 package, e-stop wiring text, "RUN-gated GVDD" not in the netlist, fuse rating, non-allowed shops) |

## Vendor check (task 1)

| Item | Claimed | Vendor page | Verdict |
|---|---|---|---|
| XING2 2207 1855KV | 12N14P, 50 mOhm, 31.6 g with wire, 29.08 x 32.6 mm, 5 mm Ti shaft, 9x4x4 NSK, 16x16 M3, 35.08 A peak, 841.9 W, 17.84 USD | All the same on [shop.iflight.com](https://shop.iflight.com/xing2-2207-4s-6s-fpv-motor-unibell-pro1464) (17.84 USD, list 20.99). A search snippet showed 19.52 USD the same day, so the price varies | Matches. Not on Amazon, Micro Center or DigiKey (finding 10) |
| Kt | 8.27/KV = 0.00446 N m/A (amplitude) | Derived. My check gives the same no-load speed: 12/sqrt(3) / (Kt/1.5) = 2,332 rad/s = 22,270 rpm, against 1855 x 12 = 22,260 rpm | Consistent |
| Rotor inertia | 2.3e-6 kg m2 | Not published | Estimate (finding 13) |
| MT6701CT-STD | LCSC C2856764, SOP-8, 14-bit, SSI | [LCSC C2856764](https://www.lcsc.com/product-detail/C2856764.html): MT6701CT-STD, SOP-8, I2C/SSI, 3.3 to 5 V. The SOP-8 pinout (1 VDD, 2 MODE, 4 GND, 6 DO, 7 CLK, 8 CSN, [datasheet copy](https://voltiq.ru/datasheets/MT6701.pdf)) matches the netlist. Stock was 0, the -R variant [C3003196](https://www.lcsc.com/product-detail/C3003196.html) exists | OK. The 15.6 MHz SSI clock was not confirmed. MODE is left floating (internal pull-up): check that high selects SSI |
| RP2354A | LCSC C41378174, QFN-60 | [LCSC C41378174](https://www.lcsc.com/product-detail/C41378174.html): RP2354A QFN-60 7x7. The pin map in `md_parts.rs` (VREG_FB pin 50 to DVDD, PWM on GPIO20..25 = slices 2..4 A/B, ADC on 40..43) is consistent with the RP2350A QFN-60 | OK. VREG_AVDD goes straight to 3V3: check the RC filter in the RP2350 hardware guide |
| DRV8300 | `actuator.json` before 09:51: DRV8300DRGER. BOM and source: DRV8300DPWR | [TI datasheet SLVSFG5D](https://www.ti.com/lit/ds/symlink/drv8300.pdf): DPW = TSSOP-20, integrated bootstrap diode, non-inverted, fixed 200 ns dead time. GVDD 5 to 20 V recommended, **21.5 V absolute max**. BSTx-SHx 21.5 V max. C_BOOT max 1 uF. Slew on SHx max 2 V/ns (D variant). The TSSOP pin table matches the netlist pin for pin | Part right. [C3036056](https://www.lcsc.com/product-detail/C3036056.html) is the right code (source). The published `handkit-md-power-bom-jlcpcb.csv` still has C2894658, a [180 ohm through-hole resistor](https://www.lcsc.com/product-detail/C2894658.html) |
| MOSFET DMN3008SFG-7 | 30 V PDFN 3.3 | [LCSC C384563](https://www.lcsc.com/product-detail/C384563.html): 30 V, 62 A (Tc), PowerDI3333-8. [Diodes](https://www.diodes.com/part/view/DMN3008SFG): 4.4 mOhm max at 10 V, Qg 86 nC at 10 V. [DigiKey](https://www.digikey.ca/en/products/detail/diodes-incorporated/DMN3008SFG-7/4967038): 17.6 A at Ta | OK. Qg 86 nC on a 100 nF bootstrap = 0.86 V droop per cycle, acceptable |
| Shunt 2 mOhm 1 W 1206 | Published C2681427, source C5127773 | C2681427 is a [battery holder](https://www.lcsc.com/product-detail/C2681427.html). [C5127773](https://www.lcsc.com/product-detail/C5127773.html) = HoLR1206D-1W-2mR-1 % | Source right, published file wrong. 30 A gives 1.8 W in a 1 W part: relies on the short-time overload rating for up to 0.5 to 2 s (check the datasheet) |
| INA181A1 | Published C2867264, source C2058943 | C2867264 is a [CD74HCT573 latch](https://www.lcsc.com/product-detail/C2867264.html). [C2058943](https://www.lcsc.com/product-detail/C2058943.html) = INA181A1IDBVR, gain 20, CM -0.2 to 26 V, 2.7 to 5.5 V ([TI](https://www.ti.com/product/INA181): 350 kHz, 2 V/us) | Source right, published file wrong. Range: 1.65 V +- 0.04 V/A = +-41 A, 20 mA per ADC count. OK for 30 A |
| TVS SMAJ15A | Published C8678, source C113958 | C8678 is an [SS34 Schottky](https://www.lcsc.com/product-detail/C8678.html). [C113958](https://www.lcsc.com/product-detail/C113958.html) = SMAJ15A, 24.4 V clamp | Clamp 24.4 V > GVDD 21.5 V abs max (finding 1) |
| NTC 10k B3950 | C25768 (published and source) | C25768 is a [22 kOhm 0402 resistor](https://www.lcsc.com/product-detail/C25768.html) | **Wrong in the source too**: the board would read a fixed temperature |
| THVD1450DRBR | C1850226 | [LCSC](https://www.lcsc.com/product-detail/C1850226.html) VSON-8 3x3. [TI](https://www.ti.com/product/THVD1450): 50 Mbps, 1/8 unit load, failsafe. The pin use (R, RE to GND, DE, D, A, B, VCC) matches the netlist | OK. Stock 0 on LCSC |
| ME6211C33 | C82942 | [LCSC](https://www.lcsc.com/product-detail/C82942.html): 2 to 6 V in, 500 mA | OK |
| 3.3 uH inductor | C42411119 | [Abracon AOTA-B201610S3R3](https://www.lcsc.com/product-detail/C42411119.html), the RP2350 reference part. Alternative [C41405891](https://www.lcsc.com/product-detail/C41405891.html) | OK |
| Crystal | 12 MHz 20 pF, C9002 | [X322512MSB4SI](https://www.lcsc.com/product-detail/C9002.html), CL 20 pF | Mismatch: 15 pF + 15 pF gives about 11 pF of load, so it runs about 100 ppm fast. Harmless for UART. Pick a 10 pF crystal as on the RP2350 reference |
| R27 20k | footprint 0402 | [C4184](https://www.lcsc.com/product-detail/C4184.html) is 0603 | JLCPCB placement mismatch |
| Bulk caps | `actuator-choice.md`: "11 x 100 uF on the driver boards" | Netlist: 2 x 10 uF 1206 + 1 x 10 uF 0805 per board, no 100 uF part ([C13585](https://www.lcsc.com/product-detail/C13585.html), [C15850](https://www.lcsc.com/product-detail/C15850.html)) | Doc claim false (finding 1) |
| Supply LRS-350-12 | 12 V 29 A | 12 V, 29 A, 348 W, overload and overvoltage in hiccup mode. OVP 13.8 to 15.4 V per a reseller copy of the datasheet ([search](https://www.arrow.com/en/products/lrs-350-12/mean-well-enterprises)) | Matches. The DigiKey part number and price were not read |
| Connectors, hub parts | XT60, JST XH, 1.27 mm headers, MAX3485 module, 40 A relay | Amazon search links, no listing read | Not verified. Many Amazon "RS-485 modules" are auto-direction boards limited to about 115 kbit/s: buy a MAX3485/THVD module with a DE pin |

## 1. Blocking: regeneration pumps the bus

Each closure ends with a 30 A deceleration that returns rotor energy to the 12 V bus.
Rerun of the workstream's own model (Kt 0.00446, J 2.3e-6 x 1.25, 6:1, 8.5 mm, 22 mm full
flexion):

- peak motor speed 850 rad/s, kinetic energy 0.5 x 2.9e-6 x 850^2 = 1.04 J;
- deceleration 18 ms, copper + MOSFET + shunt loss in that time 1.5 x 30^2 x (0.025 + 0.0066
  + 0.001) x 0.018 = 0.80 J;
- net returned to the bus: about 0.23 J per unit.

Bus capacitance: 3 x 10 uF ceramics per board. At 12 V DC bias that is about 18 uF effective,
so 11 boards give about 200 uF. The PSU output capacitance is not published: 2,000 to 4,000 uF
assumed. The PSU cannot sink current.

| Units decelerating together | 200 uF | 2,000 uF | 4,000 uF |
|---|---|---|---|
| 1 | 50 V | 19.5 V | 16.2 V |
| 5 (four fingers + thumb, a catch) | 109 V | 36 V | 27 V |

V = sqrt(12^2 + 2 E / C). Even the kindest case passes the LRS-350 OVP (13.8 to 15.4 V,
hiccup: the whole hand browns out), the firmware's own `V_MAX = 16 V` trip (the bridge turns
off mid-deceleration, so the finger loses its braking), the DRV8300 GVDD limit of 21.5 V
(GVDD is tied to VM) and finally the 30 V MOSFETs. The SMAJ15A clamps at 24.4 V, above the
GVDD limit, and absorbs about 0.4 J per pulse at best. The SIL plant (`fw-core/src/r5/plant.rs`,
`tests/r5_loop.rs`) runs on a fixed 12.0 V bus, so the firmware tests cannot see this.

Fix options: an ideal diode (or Schottky) between the PSU and the bus, so regeneration cannot
reach the PSU output; a bus bank of about 10 to 20 mF (25 V, low ESR) at the hub; a brake
chopper (MOSFET + 2 to 4 ohm, 50 W pulse resistor) clamping at about 15.5 V; GVDD from a
separate 12 V LDO or buck off VM, so GVDD stays below 20 V while VM swings. Or, in firmware,
limit the regenerative power to the copper loss. That lengthens the deceleration, and the
times must be rerun.

## 2. Blocking: supply power for a simultaneous closure

`actuator-choice.md` uses about 6 A DC per closing unit (average power). The peak is at the
end of the acceleration: mechanical power Kt x 30 x 850 = 114 W plus about 44 W of losses =
158 W, so 13 A DC per unit at 12 V. Four fingers and the thumb closing together draw about
66 A for several ms. Over the acceleration the average is about 100 W per unit, 8.4 A, so
42 A for 5 units. That is above the 29 A supply (hiccup above 105 to 125 % of rated current).
The ceramics cannot bridge it: 37 A for 15 ms is 0.55 C, which the bus caps cannot hold up.
The hub's `share` field can cap each unit, but then the closure times in `actuator.json` no
longer hold. Size the bus bank of finding 1 for both directions: 5 J of swing in 20 mF at
12 V is about 21 V^2, roughly +-1 V. Or keep a 12 V supply of at least 60 A peak.

## 3. Blocking: wrong LCSC codes in the JLCPCB files

`docs/handkit/pcb/md/power/handkit-md-power-bom-jlcpcb.csv` (written 09:32) would place a 180
ohm through-hole resistor for U2, a battery holder for RS1/RS2, a 74HCT573 for U6/U7, an SS34
Schottky for D1 and a 22 kOhm resistor for RT1 (evidence in the vendor table). The source
`handkit/pcb/src/md.rs` (09:49) fixes all of these except RT1, which is still C25768, a
22 kOhm resistor, in both. Regenerate the outputs, fix RT1 with a real 0402 10k B3950 NTC
code, and check every line against LCSC before the order.

## 4. Blocking: 11 units do not fit the forearm

`actuator.json` packs 12 cylinders of 31 x 46 mm with 1 mm between them. Three problems:

- The stack: `board.json` gives 5.6 mm (logic disc) and 6.9 mm (power disc), joined by a
  1.27 mm header, about 12.5 mm in all, against 6.0 mm in the envelope. The unit grows to
  about 53 mm.
- Clearance: 1 mm between motors leaves no path for the tendons of the proximal units. R3
  routes each tendon in a 4 mm shift housing, and the 12 V leads, the ribbon and the fan air
  need room too.
- The tendon leaves the spool radially over a 3 mm pin, which lies outside the 31 mm circle.

Rerun of the same greedy packing (`actuator.py` geometry, 300 tries, seed 2):

| Envelope | Gap | Wall | Units |
|---|---|---|---|
| 31 x 46 (theirs) | 1 mm | 2.5 | 12 |
| 31 x 46 | 5 mm (sheath) | 2.5 | 9 |
| 31 x 53 (real stack) | 1 mm | 2.5 | 9 |
| 31 x 53 | 5 mm | 2.5 | 8 |
| 31 x 46, elbow narrowing to 85 x 65 | 5 mm | 3.0 | 8 |

Moving OPP to the thenar (SPEC allows it) gives 10 needed, still more than 8 or 9. Options:
a single-disc driver (4-layer board), drivers off the units (one board per 3 to 4 units in
the elbow cap), or a smaller motor for the wrist and pronation units.

## 5. Blocking: firmware tests

`cargo test -p handkit-fw-core -j 4`: 49 passed, 1 failed (lib). The integration tests need
the `std` feature (`required-features`). With `--features std --no-fail-fast`:

| Target | Passed | Failed | Ignored |
|---|---|---|---|
| lib (unit) | 49 | 1: `r5::plant::tests::free_spin_reaches_no_load_speed` (605.2 vs 672.9 rad/s, 10 % off) | 0 |
| tests/firmware.rs | 20 | 0 | 0 |
| tests/r5_loop.rs | 1 | 2: `closure_meets_r5_speed_targets` ("did not reach 0.022: at 0.02145505 m"), `stall_pull_reaches_60n_and_respects_the_cap` ("peak 138.70235", cap 75 N x 1.15 = 86 N) | 1 (`debug_trace`) |
| **Total** | **70** | **3** | **1** |

So the closed loop does not yet show any R5 speed target, and it overshoots the tendon cap by
85 % on contact. 138.7 N on a knotted 445 N line keeps a safety factor of about 1.6 on the
knot (50 % efficiency): below SPEC's 2. The other workstream is still editing, so rerun this
before relying on it.

## 6. High: fingertip force 8 to 12 N

The tip force per tendon force in a curled index (pp 50.4, mp 27.2, dp 22.4 mm, MCP 7 mm,
PIP 6 mm, DIP = 0.75 PIP, force normal to the distal pad at 70 % of its length) is limited by
the PIP and DIP pair: 0.12 to 0.14 over poses MCP/PIP 30/45 to 60/75 deg.

| Tendon force | Fingertip |
|---|---|
| 80.2 N (30 A, model) | 9.6 to 11.2 N |
| 75 N (firmware `f_cap_peak`) | 9.0 to 10.5 N |
| 32 N (12 A continuous) | 3.8 to 4.5 N |
| 30 N (`f_cap_hold`, after `HOLD_AFTER_S = 0.5 s`) | 3.6 to 4.2 N |

So 12 N is out of reach, 8 to 10 N lasts 0.5 s, and a catch "held at least 1 s" is held at
about 4 N. 12 N needs about 90 to 100 N of tendon force: about 37 A, or a 7 mm spool
(97 N at 30 A, at the cost of speed). And the thermal limit of finding 7 still applies.

## 7. High: heat inside a closed forearm

- Motor at 12 A: copper 1.5 x 144 x 0.025 = 5.4 W. At the assumed 10 K/W that is +54 K over
  the forearm air.
- Driver at 12 A: MOSFETs and shunts about 1.5 x 144 x 0.0076 = 1.6 W, plus logic about
  0.2 W. A 30 mm disc has about 14 cm2 of surface: at h = 10 W/m2K that is 70 K/W, so +100 K
  in still air. The power disc sits on the 1.27 mm header and screws, with no copper path to
  a heat sink.
- Six units holding at 12 A: about 45 W. Forearm skin about 0.06 m2 (mean perimeter 225 mm x
  265 mm). Free convection plus radiation, about 0.6 W/K, gives +75 K of air rise without
  fans. With the two 40 mm fans (NF-A4x10 5V, about 2.3 l/s each, 5.5 W/K of air) it falls
  to about +8 K, but only if air really flows through the Voronoi skin.
- The logic disc (RP2354A, LDO, THVD1450) is screwed to the motor base, the stator's heat
  path. The firmware lets the winding reach 80 C before derating and 100 C before hold-only.
  The RP2350 is rated for -40 to 85 C ambient.
- At stall (fixed electrical angle), one phase carries up to 30 A DC: about 5.9 W in one leg
  plus 1.8 W in its shunt, for up to 2 s.

Measure before claiming 12 A continuous. Put a thermal pad from the power disc to a metal
spine, keep the fans mandatory, and move the logic disc off the motor base or check the
board temperature.

## 8. High: fusing

One 30 A ATC fuse at the supply. The LRS-350-12 hiccups at 105 to 125 % (30 to 36 A), so the
fuse never opens before the supply limits. It protects nothing downstream. Each unit's 12 V
lead and its gauge are not specified, and a shorted bridge can draw the full 30 A plus the
bus bank. Add one fuse per unit (7.5 to 10 A blade or resettable) at a hub distribution
block, and name the lead gauge (18 AWG or heavier for 13 A peaks). In the BOM, the fuse line
says 30 A while its link searches "ATC 20A".

## 9. High: ground loop through the ribbon

Each disc joins power ground and logic ground (J8 pins 1 and 13). The 28 AWG ribbon carries
5V, GND, A, B, RUN, GND to every unit, and each unit also has its own 12 V return to the hub.
With an 18 AWG 0.5 m return (about 10 mOhm) and two 28 AWG ribbon grounds (about 50 mOhm),
about 16 % of a unit's 13 A return current (about 2 A) flows in the ribbon. That is above
what 28 AWG should carry, and it adds hundreds of mV of noise to the RS-485 and RUN
references. Fix: one star point at the hub, heavy returns, the ribbon ground as a signal
reference only, and a 12 V pair per unit routed beside its ribbon drop.

## 10. Medium: SPEC compliance of the sources

- The XING2 2207 is sold by iFlight's store, GetFPV, RaceDayQuads, RobotShop and Pyrodrone
  ([search](https://www.getfpv.com/iflight-xing2-2207-motor-1855kv-2755kv.html)). No Amazon,
  Micro Center or DigiKey listing was found. SPEC 4T asks for those shops: the owner must
  accept the exception or a listed alternative is needed.
- The shaft is solid titanium. SPEC prefers a hollow shaft (wiring and the encoder).
- Other BOM lines outside the allowed shops: heat shrink (a fruugo.ca link), 22 AWG wire
  (RobotShop). Every R5 bearing, magnet, relay, ribbon and RS-485 module line is an Amazon
  search link with no listing read.

## 11. Medium: wrist pulley

The 2.05 N m wrist torque assumes an 18 mm radius pulley (36 mm diameter). For
flexion-extension the pulley plane is palmar-dorsal, inside a 40 mm wrist with 2.5 mm walls
(35 mm clear), and the tendons and carpal tunnel need room too. A 14 mm pulley still gives
1.6 N m and 300 deg/s easily: the wrist speed (target 300 deg/s, motor speed needed 94 rad/s)
has a wide margin.

## 12. Medium: encoder stack-up

`board.json`: logic disc on 3.5 mm standoffs, MT6701 (SOP-8, 1.75 mm tall) on the top side
under the shaft. The magnet is 2.5 mm thick, glued on the shaft end, with a 1 to 2 mm gap
wanted. 1.75 + 1.0 + 2.5 = 5.25 mm > 3.5 mm, unless the motor base has a recess of at least
1.75 mm round the circlip. Not measured. The M3 screws into a 2207 base must also stay short
of the windings.

## 13. Medium: speed targets rest on an estimated inertia

Same model, rerun independently (1 us steps, voltage limit 12/sqrt(3) x 0.95, back EMF
(2/3) Kt w, R 25 mOhm, 8 N load, eta 0.85):

| Rotor inertia | Last 40 deg (9.08 mm), rest to rest | Full flexion (22.0 mm) |
|---|---|---|
| 2.3e-6 (x 1.0) | 21.8 ms | 33.9 ms |
| x 1.25 (their model) | 24.3 ms | 37.8 ms |
| x 1.5 | 26.6 ms | 41.4 ms |
| x 2.0 | 30.6 ms (fails) | 47.7 ms |

Current needed for 30 ms on the last 40 deg (at x 1.25): about 21 A. The 22 mm and 9.08 mm
excursions are right for MCP 0..90 (7 mm) and PIP 0..105 (6 mm), with the DIP coupled.
Human FDP excursion is larger (about 30 mm), but the excursion follows the pulley radii
chosen. The peak motor speed (about 8,000 rpm) and the voltage are not limiting: at
950 rad/s the back EMF is 2.8 V, against 6.6 V available. Inductance (not published) adds
under 1 V at these speeds. The spool tendon force at 30 A (80.2 N), the wrist torque
(2.05 N m) and the wrist time to 300 deg/s (about 10 ms) reproduce. The series elastic
required by SPEC 4T is not in the timing model: with a 1.4 kg reflected mass behind the
spring, the finger lags the spool.

## 14. Low

- `actuator.json` said DRV8300DRGER (VQFN-24) until 09:51 while the board uses DRV8300DPWR
  (TSSOP-20). The source now agrees. The PW variant has a fixed 200 ns dead time and no DT
  pin.
- `md.rs` header comment: "RUN-gated gate-driver supply". The netlist ties GVDD (U2 pin 7)
  straight to VM, with no gating. The hardware stop is the hub relay only. That works
  (losing GVDD turns all gates off), but fix the doc.
- No gate resistors. With 750 mA / 1.5 A drive and Qg 86 nC the SH slew is about 1 V/ns,
  under the 2 V/ns limit of the D variant. Fit 0 ohm 0402 pads anyway, to tune EMI.
- E-stop text conflict in `bom.csv`: the `estop` line still sends NC #1 to the AC live line and
  NC #2 to J25 (an R3 carrier connector). The `vm_relay` line puts the button in the relay
  coil circuit. Pick one and write it once. Fail-safe check: RUN_IO has a 20k pull-down
  (R27), so a cut ribbon reads as stop. Good.
- RS-485 at 6 Mbit/s: frames check out (160 bytes = 267 us, 22 bytes = 37 us in a 45 us slot,
  762 us of the 1 ms cycle). Each driver needs DE released within about 8 us of its last
  stop bit (use PIO or DMA end of transfer, not an interrupt-latency loop). The RP2350 UART
  divisor at 150 MHz is 1.5625, which is exact. The flat ribbon carries A and B side by side,
  not twisted: fine at a few metres. Terminate at both ends (JP1 on the last disc plus the hub
  module's resistor).
- The 5 V logic feed over the ribbon is about 11 x 50 mA = 0.55 A in 28 AWG. The drop is
  about 0.1 to 0.2 V, which the ME6211 can take.
- No USB on the discs: the firmware goes in over SWD test points (TP1 to TP4) on 11 boards
  inside a forearm. Plan a pogo jig or a bootloader over the bus.
- VREG_AVDD (pin 46) goes straight to 3V3. Compare with the filter in the RP2350 hardware
  design guide.
- `docs/handkit/pcb/README.md`, `electrical.md` and `docs/handkit/bom/README.md` still
  describe the R3 carrier and the 6 V servos.

## 15. Shops (task 5)

| Line | Shop | Buyable as listed? |
|---|---|---|
| XING2 2207 1855KV | iFlight store, US hobby shops | Yes, but not in an allowed shop |
| HK-MD parts | LCSC/JLCPCB | Yes after the code fixes. Stock 0 on 2026-11-27 for MT6701CT-STD, THVD1450DRBR and AOTA-B201610S3R3. The alternatives C3003196 and C41405891 exist. THVD1450 needs a second source (THVD1450DR SOIC or a MAX3485 class part) |
| LRS-350-12 | DigiKey | Yes (number and price not read) |
| Heat shrink | fruugo.ca | Not an allowed shop |
| 22 AWG wire | RobotShop | Not an allowed shop |
| Bearings 6700ZZ / 6802ZZ, 6 x 2.5 mm diametric magnets, 40 A relay, ribbon, RS-485 module | Amazon searches | Probably, no listing read |
