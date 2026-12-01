# HandKit electrical design (SPEC revision R3)

Date 2026-11-26. Revision R2: 13 STS3215 (11 flexors + 2 wrist) and 5 SC09 (abductions), 6 V
20 A supply, firmware cap 16 A. Revision R3: the 5 SC09 move into the palm on one cable (J18,
thumb bus), two 5 V PWM fans in the servo bay (J26, J27), servo temperature read over the bus. All figures are computed from datasheets and listings, not
measured. Section 9 lists what to measure on the first build.

## 1. Block diagram

```
Mains -> rocker + e-stop NC #1 (in series, AC live line) -> 6 V 20 A supply
  + lead: 12 AWG -> 20 A ATC inline fuse -> XT60 -> J1 pad 1 (VIN) -> Q1 SQP120P06-07L
         (reverse polarity, heatsink) -> V6S rail -> C1 C2 (2 x 1000 uF) -> J10..J18 pin 2
                                              \-> U5 MP1584EN buck 5 V -> D1 1N5819 -> Pico VSYS
                                                                     \-> J26 J27 fans (+5 V)
  - lead: 12 AWG -> XT60 -> J1 pad 2 (GND)
Servo returns (J10..J18 pin 1) and C1 C2 negative -> GND_S -> R1 || R25 (2 x 5 mOhm) -> GND
Pico 3V3_OUT -> 74HC126, CD4051, MCP6002, FSR dividers, pull-ups
E-stop NC #2 -> J25 -> GP6 (firmware torque off in 4 ms)
```

Changes from R1: the 10 A input path (5 x 20 mm fuse on the board, 5.08 mm screw terminals,
switch loop J2 on the 6 V side, IRF4905) is gone. The rocker and the first e-stop contact now
switch the supply's AC input, where their AC ratings apply and they carry about 1 A instead of
16 A. The fuse moves onto the + lead next to the supply, where it also protects the wire.

## 2. Pico 2 pin map

Identical to `handkit/fw-pico/src/board.rs` (`BUS_PINS = [(0, 1, 2), (8, 9, 7), (10, 11, 12)]`
as TX, RX, DIR): checked pin by pin on 2026-11-26.

| Pico pin | GPIO | Net | Function |
|---|---|---|---|
| 1 | GP0 | TX_F | fingers bus UART0 TX, into 74HC126 gate 1 |
| 2 | GP1 | RX_F | fingers bus UART0 RX, from BUS_F through 1k (R8) |
| 4 | GP2 | DIR_F | fingers bus direction, high = transmit |
| 5, 6, 7 | GP3, GP4, GP5 | MUX_A, MUX_B, MUX_C | CD4051 select A, B, C (S0, S1, S2) |
| 9 | GP6 | ESTOP | J25 pin 1, 10k pull-up (R24), NC contact to GND: high = stop |
| 10 | GP7 | DIR_T | thumb bus direction, high = transmit |
| 11 | GP8 | TX_T | thumb bus UART1 TX, gate 2 |
| 12 | GP9 | RX_T | thumb bus UART1 RX, through 1k (R9) |
| 14 | GP10 | TX_W | wrist bus TX (PIO0), gate 3 |
| 15 | GP11 | RX_W | wrist bus RX (PIO0), through 1k (R10) |
| 16 | GP12 | DIR_W | wrist bus direction, high = transmit |
| 17 | GP13 | FAN_PWM | both fans, pin 4 of J26 and J27: 25 kHz PWM (R3) |
| 19 | GP14 | FAN_TACH1 | fan 1 tach (J26 pin 3), open collector: enable the Pico pull-up, 2 pulses per turn (R3) |
| 21 | GP16 | FAN_TACH2 | fan 2 tach (J27 pin 3), same (R3) |
| 20 | GP15 | LED_ST | green status LED D3 through 330 (R21); GP25 is the LED on the Pico |
| 31 | GP26 / ADC0 | ADC_MUX | CD4051 common (FSR dividers) |
| 32 | GP27 / ADC1 | VSENSE | V6S through 22k / 10k (R16, R17), 100 nF (C7) |
| 34 | GP28 / ADC2 | ISENSE | current amplifier output through 1k / 100 nF (R20, C6) |
| 36 | 3V3_OUT | 3V3 | logic supply for U2, U3, U4 and the FSRs |
| 39 | VSYS | VSYS | from the buck through D1 |
| 3, 8, 13, 18, 23, 28, 33, 38 | GND | GND | |

Free: GP17 to GP22, RUN, ADC_VREF, 3V3_EN, VBUS.

CD4051 channels: thumb X0 (pin 13), index X1 (pin 14), middle X2 (pin 15), ring X3 (pin 12),
little X4 (pin 1); X5 to X7 tied to GND (a zero reference). This is the firmware order Y0 thumb
.. Y4 little. Pins 6 (INH), 7 (VEE), 8 (VSS) to GND, 16 (VDD) to 3V3.

Servo types per id: SC09 on 1, 4, 7, 10 (finger abductions) and 14 (thumb_cmc_abd); STS3215 on
2, 3, 5, 6, 8, 9, 11, 12, 13, 15, 16, 17, 18.

**Bus membership (R3).** Ids are unchanged; the bus each id sits on changes, because the five
SC09 now share one palm cable:

| Bus | Connectors | Ids |
|---|---|---|
| Fingers (UART0) | J10 J11 J12 J13 | 2, 3 / 5, 6 / 8, 9 / 11, 12 (8 STS3215, forearm) |
| Thumb (UART1) | J14, J15, J18 | 13 / 15, 16 (STS3215, forearm) / 1, 4, 7, 10, 14 (SC09, palm) |
| Wrist (PIO) | J16, J17 | 17 / 18 |

The firmware's id-to-bus table must follow this (it assumed 1 to 12 on the fingers bus).

**Fans.** 4-pin PC fan headers J26 and J27 (1 GND, 2 +5 V from the buck, 3 tach, 4 PWM). Use
4-pin 5 V PWM fans (Noctua NF-A4x10 5V PWM class): the PWM input is driven straight from GP13 at
3.3 V (Intel fan spec: 25 kHz, the fan pulls pin 4 up internally; RP2350 pins are 5 V tolerant
while powered). A 3-pin fan on the same header runs at full speed. Two 40 mm 5 V fans draw about
0.1 A each from the buck (3 A module).

**Palm cable.** J18 carries V6S, GND_S and BUS_T on one 900 mm 5264 lead through the 22 mm wrist
bore, along the gimbal axes with a service loop (rule D5), to the first palm SC09; the others
chain through their pass-through boards. No palm hub board: the pass-through boards already do
that job, and one fewer board means one fewer connector in the hand. A hub would make sense
only if the FSR wires joined the same cable.

## 3. Current budget

STS3215 7.4 V version at 6 V: stall about 15 kg.cm (SPEC R2), stall current about 2.2 A (2.7 A
at 7.4 V scaled by 6 / 7.4; not measured), no-load holding about 0.02 A. SC09 at 6 V: stall
1.0 A, 2.3 kg.cm. Current taken as proportional to torque.

Spool pull at STS3215 stall: 15 kg.cm / 0.75 cm = 20 kg = 196 N. The firmware caps a tendon at
110 N, so a flexor at the cap draws 110 / 196 x 2.2 A = 1.25 A.

| Case | Arithmetic | Current |
|---|---|---|
| Idle, torque on, no load, fans on | 18 x 0.02 A + logic 0.05 A + fans 0.2 A x 5/6 | 0.6 A |
| Grasp average (close, hold, open) | 11 x 0.5 A + 5 x 0.1 A + wrist 2 x 0.5 A + 0.1 A | 7.1 A |
| Firm grasp, design case (10 N fingertip, about 70 N per tendon) | 11 x 0.79 A + 5 x 0.15 A + wrist 2 x 1.0 A + 0.3 A | 11.8 A |
| Full squeeze at the 110 N cap, wrist holding | 11 x 1.25 A + 5 x 0.15 A + wrist 2 x 1.1 A + 0.3 A | 17.0 A |
| Same with both wrist servos at stall | 13.75 + 0.75 + 2 x 2.2 + 0.3 | 19.2 A |
| Everything stalled (fault) | 13 x 2.2 A + 5 x 1.0 A | 33.6 A |

Decisions:
- The 20 A supply covers every case up to the full squeeze with the wrist stalled (19.2 A). The
  firmware cap of 16 A (ISENSE on ADC2) trims the full squeeze by about 6 %.
- A full stall of every servo (33.6 A) runs the supply into its own current limit; the 20 A
  fuse then clears within seconds.

## 4. Power path sizing

**Supply.** 6 V 20 A 120 W, one supply on one rail. Two 10 A supplies on split rails (SPEC R2
option) were not chosen: they need a second input, split servo rails on the board and two
current senses, and the firmware cap is one number.

**Mains side.** Rocker (KCD4, 16 A 250 V AC) and e-stop NC #1 in series in the live wire of a
3-wire cord, earth to the supply's earth terminal. At 120 W out and about 85 % efficiency the
input is 1.2 A at 120 V. When the e-stop opens, the supply output decays in tens of ms under
load; the firmware (NC #2 on GP6) turns torque off within 4 ms anyway. Mains wiring belongs in a
closed box and is the one step a home builder must get checked.

**Fuse.** 20 A ATC/ATO blade fuse in an inline holder with 12 AWG leads, on the + lead next to
the supply. A blade fuse holds 110 % of its rating for 100 h and opens at 135 % within minutes,
so the 16 A cap never trips it, and a short (supply limit, about 22 to 24 A) clears it.

**Wire and connector.** 12 AWG copper, 5.2 mOhm/m. Two 0.5 m leads at 16 A: drop 2 x 0.5 x
0.0052 x 16 = 0.083 V, loss 1.3 W. XT60 (30 A, keyed) between supply leads and board leads: it
cannot be mated reversed. J1 is two plated holes (2.6 mm drill, 4.6 mm pads, 10 mm apart) for
the 12 AWG leads, soldered directly, so no screw terminal sets the current limit.

**Reverse polarity, Q1.** SQP120P06-07L P-MOSFET (60 V, 8.8 mOhm max at Vgs -4.5 V, 6.7 mOhm at
-10 V), high side: drain to VIN, source to V6S, gate to GND through 22k (R23), so Vgs = -6 V with
the right polarity. Reversed, the gate sits above the source and the body diode is reversed:
nothing flows. Take 8 mOhm at -6 V and 25 C, 11 mOhm hot (x 1.4):

| Current | Loss I^2 R (11 mOhm) | Bare TO-220 (62 K/W) | Clip heatsink (about 19 K/W in all) |
|---|---|---|---|
| 12 A | 1.6 W | +98 K, too hot | +30 K, Tj about 55 C |
| 16 A | 2.8 W | too hot | +53 K, Tj about 78 C |
| 20 A | 4.4 W | too hot | +84 K, Tj about 109 C (max 175 C) |

The IRF4905 of R1 (35 mOhm at -6 V) would lose 9 W at 16 A: replaced. The tab and heatsink are
at drain potential (VIN): nothing metal may touch them. Gate maximum +-20 V.

**Shunts R1, R25.** Two 5 mOhm 2512 2 W in parallel (2.5 mOhm) on the bottom side, between GND_S
(servo returns, C1 C2 negative) and GND. At 16 A: 0.64 W in all, 0.32 W each; at 20 A 0.5 W each.
Ground offset between servo and logic ground: 40 mV at 16 A.

**Current amplifier U4.** MCP6002, non-inverting, gain 1 + 39k / 1k = 40. Output 2.5 mOhm x 40
= **0.1 V/A** (was 0.2 V/A in R1: the firmware constant must change). ADC full scale 3.3 V =
33 A, 8 mA per count. Filter 1k / 100 nF: fc = 1.6 kHz. Input offset up to 4.5 mV = 1.8 A
worst case at the output: the firmware takes a zero reading at start-up with torque off; a
negative offset clips at 0 V, so the bottom 1.8 A may read 0 on an unlucky part (typical parts
are within 0.5 A). The 16 A cap reads 1.6 V, mid-scale.

**Supply sense.** V6S through 22k / 10k: ratio 3.2, 6 V gives 1.875 V, full scale 10.56 V
(firmware `SUPPLY_DIVIDER = 3.2`).

**Bulk capacitance C1 C2.** 2 x 1000 uF 16 V. A 10 A step before the supply responds (about
100 us): dV = 10 x 100e-6 / 2000e-6 = 0.5 V, so V6S stays above 5.5 V, inside both servo ranges.

**Board copper.** Order 2 oz (70 um) outer copper. IPC-2221 external layer, 20 K rise:
cross-section A = (I / (0.048 x 20^0.44))^(1/0.725) mil^2.

| Path | Current at the cap | Needed width, 2 oz | Width on the board |
|---|---|---|---|
| VIN, J1 to Q1 drain (F.Cu zone) | 16 A | 4.5 mm | 9 mm zone, 2.6 mm neck at Q1 for the last 4 mm, plus a 1.6 mm strap |
| V6S, Q1 source to C1 C2 (F.Cu zone) | 16 A | 4.5 mm | 28 x 11 mm area |
| V6S strip to J10..J15 (F.Cu + B.Cu) | 14.5 A | 3.9 mm | 2.6 + 2.6 mm |
| GND_S strip from J10..J18 to the shunts (F.Cu + B.Cu) | 16 A | 4.5 mm | 2.8 + 2.8 mm, then a 5 mm B.Cu area |
| GND, shunts to J1 pad 2 (both ground pours) | 16 A | 4.5 mm | pours on both layers, cut by signal tracks; narrowest neck not measured |

With 1 oz copper every strip would need about twice the width: 2 oz is required, not optional.

**Connector current.** 5264 / 5267 Mini-SPOX contacts are rated about 3 A. At the 110 N cap:
finger chain (J10..J13) 2 x STS3215 1.25 A = 2.5 A; J14 (id 13) 1.25 A; J15 (ids 15, 16) 2.5 A;
J16, J17 one STS3215 each, 1.25 A (2.2 A at stall). Palm J18: 5 SC09 at about 0.15 A = 0.75 A in
use; all five at stall (5 A) only in a fault, which the SC09 max torque register (16) keeps
short. A finger chain at full stall (4.4 A) is over the rating: the per-servo torque limit keeps
it to short peaks.

**Logic supply.** U5 MP1584EN set to 5.0 V into D1 1N5819 to VSYS. At 6 V in the module may give
4.8 to 5.0 V; VSYS 4.5 to 4.7 V is inside the Pico's 1.8 to 5.5 V. D1 keeps USB power out of the
buck. D2 red LED through 2.2k from V6S.

## 5. Half-duplex bus circuit and loading

One circuit per branch (fingers F, thumb T, wrist W), one gate of the 74HC126 (U2, 3.3 V) each:

```
GPIO TX -> 74HC126 A ; GPIO DIR -> 74HC126 OE (active high) ; Y -> 100 ohm -> BUS
BUS -> 10k pull-up to 3V3 ; BUS -> 1k -> GPIO RX ; BUS -> pin 3 of each branch connector
```

- DIR high = transmit, same polarity as the firmware (`DIR_TX_HIGH = true`).
- Series resistor cut from 220 to 100 ohm in R2 for the heavier load. Loading (R3): fingers 8
  servos, thumb 8 (3 STS3215 + 5 SC09, the palm five at the end of a 900 mm lead), wrist 2. The
  servo input circuit is not documented. Worst case assumed: each servo pulls its line up with
  10k to 5 V, 8 in parallel = 1.25 kOhm. Low level with 100 ohm plus about 50 ohm of driver:
  5 x 150 / 1,400 = 0.54 V, under a 1.0 V input-low threshold (12 servos would give 0.76 V).
- When the buffer is off and the servos pull to 5 V, the clamp current into U2's output is set by
  the pull-ups (at most 5 V / 1.25 kOhm = 4 mA in all), under the 20 mA rating; the 1k on RX limits
  the Pico pin. RP2350 GPIOs are 5 V tolerant while powered.
- High level: the buffer drives 3.3 V. If the STS3215 input needs more than 3.3 V (5 V CMOS,
  0.7 x VCC = 3.5 V), the bus will not work and U2 must run at 5 V with a level-shifted RX:
  check with one servo in the smoke test (assembly.md stage 2).
- Edge time on the thumb bus: 150 ohm x about 230 pF (1.5 m of cable plus 8 servo inputs) =
  35 ns against a 1 us bit.
- Unused gate 4: inputs to GND, output (pin 11) no connect.

## 6. Bus timing at 1 Mbps

8N1: 10 bits per byte = 10 us per byte. The firmware drives all three buses side by side
(`docs/handkit/firmware/protocol.md` section 6); the numbers below match it.

**Packets.** Instruction: `FF FF ID LEN INST P1..Pn CHK`, LEN = n + 2. Status reply:
`FF FF ID LEN ERR P1..Pn CHK`.
- SYNC_WRITE (0x83) to N servos, L data bytes each: 8 + N (1 + L) bytes.
- READ (0x02) of n bytes: request 8 bytes; reply 6 + n bytes.
- SYNC_READ (0x82) of n bytes from N servos: request 8 + N bytes; N replies of 6 + n bytes.

**Feedback read (R3)** of position, speed, load, voltage and temperature (addresses 56 to 63,
n = 8), so the firmware can derate on temperature (rule D3): READ = request 80 us + reply
140 us + 20 us return delay (register 0; not measured) = 240 us. SYNC_READ of N servos = (8 + N)
x 10 us + N x 140 us + N x 20 us.

| Bus | Servos | Goals SYNC_WRITE (L = 2) | Reads per tick | Total | Feedback per servo |
|---|---|---|---|---|---|
| Fingers | 8 STS3215 | 8 + 8 x 3 = 32 bytes = 320 us | SYNC_READ of 8: 160 + 1,120 + 160 = 1,440 us | 1,760 us | 500 Hz |
| Thumb | 3 STS3215 + 5 SC09 | 32 bytes = 320 us | SYNC_READ of 3 STS3215: 110 + 420 + 60 = 590 us, plus 3 SC09 READs = 720 us | 1,630 us | STS3215 500 Hz, SC09 300 Hz (round robin) |
| Wrist | 2 STS3215 | 14 bytes = 140 us | SYNC_READ of 2: 100 + 280 + 40 = 420 us | 560 us | 500 Hz |

Every bus fits in the 2 ms tick with 240 us or more to spare, and the fingers now get 500 Hz
feedback (all 8 STS3215 accept SYNC_READ). The thumb bus mixes byte orders: each servo's 2 bytes
in the SYNC_WRITE go in its own order (SC09 big-endian, STS3215 little-endian), as the firmware
already does. Temperature changes slowly, so reading it at a lower rate (one servo per tick)
and keeping n = 6 is an equally valid firmware choice.

**Temperature derating (SPEC R3, rule D3).** Present temperature, address 63, 1 byte, degrees C,
on both servo types. Tendon cap halves at 60 C, drops to the 55 N hold cap at 65 C; the servo
cuts out at 70 C. The fans run from GP13 PWM: suggested 30 % below 45 C, 100 % from 55 C.

## 7. Protocol notes: SCS0009 (SC09) and STS3215 (ST3215)

Same packet shape and instruction set: PING 0x01, READ 0x02, WRITE 0x03, REG_WRITE 0x04,
ACTION 0x05, SYNC_READ 0x82, SYNC_WRITE 0x83. Broadcast id 0xFE. Checksum
`CHK = ~(ID + LEN + INST + P1 + ... + Pn) & 0xFF`. Baud register value 0 = 1 Mbps on both.

**Byte order differs.** SCS is big-endian (Feetech `SCSCL`, `End = 1`); STS is little-endian.

Examples (WRITE goal position, address 42):
- SC09 id 1 to 512 (0x0200): `FF FF 01 05 03 2A 02 00 CA`
  (0x01 + 0x05 + 0x03 + 0x2A + 0x02 + 0x00 = 0x35, ~0x35 = 0xCA).
- STS3215 id 17 to 2048 (0x0800), low byte first: `FF FF 11 05 03 2A 00 08 B4`
  (0x11 + 0x05 + 0x03 + 0x2A + 0x00 + 0x08 = 0x4B, ~0x4B = 0xB4).

**Position scale.** SCS: 0 to 1023 over 300 deg (0.293 deg/count). STS: 0 to 4095 over 360 deg
(0.088 deg/count), magnetic encoder.

| Item | SCS0009 address (bytes) | STS3215 address (bytes) |
|---|---|---|
| ID | 5 (1) | 5 (1) |
| Baud rate | 6 (1) | 6 (1) |
| Return delay (2 us units) | 7 (1) | 7 (1) |
| Min / max angle limit | 9 / 11 (2) | 9 / 11 (2) |
| Max torque (EEPROM) | 16 (2) | 16 (2) |
| Torque enable | 40 (1) | 40 (1) |
| Acceleration | none | 41 (1) |
| Goal position | 42 (2) | 42 (2) |
| Goal time | 44 (2) | 44 (2) |
| Goal speed | 46 (2) | 46 (2) |
| Torque limit (RAM) | none | 48 (2) |
| EEPROM lock | 48 (1) | 55 (1) |
| Present position | 56 (2) | 56 (2) |
| Present speed | 58 (2) | 58 (2) |
| Present load | 60 (2) | 60 (2) |
| Present voltage (0.1 V) | 62 (1) | 62 (1) |
| Present temperature (C) | 63 (1) | 63 (1) |
| Moving | 66 (1) | 66 (1) |
| Present current | 69 (2) in the SCSCL map, not on the SC09 sheet | 69 (2) |

Notes:
- SCS has no RAM torque limit (48 is its EEPROM lock); STS has one at 48. With R2 every flexor
  is an STS3215, so the 110 N tendon cap uses the RAM torque limit and the present current (69).
- SYNC_READ confirmed for STS only.
- Load and speed carry a sign bit (load bit 10, speed bit 15).
- SC09 position sensor is a potentiometer (about 100k cycles); in R2 it only moves the
  abductions.
- Set ids one servo at a time (factory id 1).

## 8. ADC channels

| ADC | Signal | Scale |
|---|---|---|
| ADC0 GP26 | FSR via CD4051 | 3.3 V x 10k / (10k + R_fsr) |
| ADC1 GP27 | V6S / 3.2 | 1.875 V at 6 V |
| ADC2 GP28 | supply current | 0.1 V/A, 33 A full scale, zero at start-up |

## 9. What to measure on the first build

- Idle bus voltage with one STS3215 and with one SC09 connected; whether each answers at a
  3.3 V drive level.
- Bus low level with all 12 fingers servos connected (scope at J10 pin 3, under 1.0 V).
- STS3215 stall current at 6 V (the 2.2 A here is scaled, not read).
- Buck output and VSYS at 6 V input.
- ISENSE zero offset with torque off; ISENSE against a meter at 2, 8 and 16 A.
- Q1 heatsink and the shunts after 5 min at 12 A and at 16 A.
- V6S at C1 during a firm grasp (above 5.5 V).
- Return delay on a scope.
