# HandKit carrier board: assembly (SPEC revision R3)

Board: 90 x 60 mm, 2 layers, **2 oz copper** (order option), 62 through-hole parts and two SMD
shunts (R1, R25, bottom), 64 components in all. Every part is hand solderable. Allow about 2 hours.

![Top side](render/top.png)
![Populated board](render/populated.png)
![Bottom side](render/bottom.png)

## Tools

- Temperature-controlled iron, 2 mm chisel tip, 330 to 350 C; 0.8 mm rosin-core solder; flux.
- A large tip (4 to 5 mm chisel) or a 60 W+ iron at 380 to 400 C for J1 (12 AWG leads into 2 oz
  copper zones), R1, R25, Q1 and the servo connector V+ and GND pins. 2 oz copper soaks up heat:
  preheat the board with a hot air gun or a hot plate at 100 C if joints stay dull.
- Flush cutters, tweezers, desoldering wick, multimeter, wire stripper for 12 AWG, heat shrink and
  a heat gun, masking tape or Blu-Tack.
- A small screwdriver for the buck module trimmer.
- For the first power-up: a bench supply with a current limit (6 V, 0.5 A).

## Before soldering

1. Set the buck module (U5) to 5.0 V on its own: feed IN+ / IN- from 6 to 12 V, turn the trimmer
   until OUT reads 5.0 V. Many modules ship at their maximum output.
2. Check resistor values with the meter.
3. Sort the parts in the order of the steps below.

## Soldering order (lowest parts first)

| Step | Parts | Notes |
|---|---|---|
| 1 | R1, R25 (5 mOhm 2512, bottom side) | The only SMD parts. Tin one pad, place the part with tweezers, solder the other pad, reflow the first. Not polarised. Use the large tip: both pads sit in copper zones. |
| 2 | Under the Pico: R11, R12, R13, R14, R15 (10k), R16 (22k), R17 (10k) | Flat, leads clipped short on both sides. They cannot be reached once the sockets are on. |
| 3 | Under the Pico: C4, C7 (100 nF), U3 (CD4051) | U3 polarity: notch toward the left (toward R15), pin 1 at the square pad. Solder U3 directly, no socket. |
| 4 | R2, R3, R4 (100); R5, R6, R7 (10k); R8, R9, R10 (1k); R18 (1k), R19 (39k), R20 (1k), R21 (330), R22 (2.2k), R23 (22k), R24 (10k) | All flat. Not polarised. R2 to R4 are 100 ohm in R2 (220 in R1). |
| 5 | D1 (1N5819) | Polarity: band (cathode) on the square pad, the left one, as the silk shows. Cathode to VSYS. |
| 6 | C3, C5, C6 (100 nF) | Not polarised. |
| 7 | U2 (74HC126), U4 (MCP6002) | Polarity: notch on the left, pin 1 at the square pad. Direct, or in DIP sockets. |
| 8 | D2 (red, power), D3 (green, status) | Polarity: short leg and flat side to the square pad. |
| 9 | TP1 to TP5 | Small loops from clipped resistor leads. |
| 10 | J20 to J25 (JST XH 2-pin) | Latch the way the silk outline shows. |
| 11 | J10 to J18 (Mini-SPOX 3-pin vertical); J26, J27 (4-pin fan headers) | Servo connectors: pin 1 (square) GND, pin 2 V+, pin 3 DATA. V+ and GND pins sit in zones: large tip, hold longer. J18 (PALM) is the last one, at the right end of the row. Fan headers, right edge: pin 1 (square) GND, 2 +5 V, 3 tach, 4 PWM; the polarising wall faces the board edge, as the silk outline shows. |
| 12 | U1 sockets: two 1 x 20 female headers | Plug the Pico 2 into both rows, place them, solder the four corner pins, check flat, solder the rest, remove the Pico. USB toward the left edge. |
| 13 | U5 buck module on a 1 x 4 header strip | Set to 5.0 V first. Pads IN, G, G, OUT (silk). Module flat over the outlined area. |
| 14 | Q1 (SQP120P06-07L) with its clip heatsink | Polarity: metal tab toward the bottom edge (servo connector side), legs G, D, S left to right, as the silk shows. Clip the heatsink on first. Tab and heatsink are at VIN: nothing metal may touch them. |
| 15 | C1, C2 (1000 uF) | Polarity: long leg (+) to the square pad marked "+". Tallest parts. |
| 16 | J1: 12 AWG red to pad "+" (lower hole, y 21), 12 AWG black to pad "-" (upper hole, y 11) | Strip 4 mm, twist, tin, push through from the top, solder from the bottom with the large tip until the solder wicks to the top pad. Leads about 0.3 m, XT60 female on the free end (red to the + side of the housing). Zip-tie the leads to a standoff so the joints carry no pull. |

After soldering: clip all leads on the bottom to 1.5 mm or less (5 mm standoffs), clean the flux,
inspect every joint. Check with the meter that TP1 (V6S), TP2 (5V), TP3 (3V3) and the J1 pads
are not shorted to TP4 (GND).

## Supply side (off the board)

- Supply + output: 12 AWG red, 20 A ATC inline fuse holder close to the supply, XT60 male.
  Supply - output: 12 AWG black to the XT60 male. Check polarity at the XT60 with the meter
  before the first mating: + on the contact marked + on the housing.
- Mains: 3-wire cord. Live through the rocker and e-stop NC #1 in series to the supply L
  terminal, neutral to N, earth to the earth terminal. Everything mains-side inside a closed box
  with strain relief. If you have not wired mains before, have it checked.
- E-stop NC #2 to J25 with 22 AWG and a JST XH housing.

## Palm cable and fans (R3)

- Palm cable J18: one 5264 3-wire lead, 900 mm, from J18 through the 22 mm wrist gimbal bore to
  the first palm SC09 (id 1, 4, 7, 10 or 14, whichever sits nearest the wrist). The other four
  chain through the pass-through boards that ship with them. Route the lead along the gimbal
  axes and leave a 40 mm service loop on each side of the wrist (rule D5); move the wrist
  through its full range by hand before you tie it down. No connector inside the bore.
- Fans: two 40 mm 5 V 4-pin PWM fans in the servo bay, plugged into J26 (fan 1) and J27 (fan 2).
  The 4-pin housing only fits one way. A 3-pin fan also fits (pins 1 to 3) and runs at full
  speed.

## Smoke test

Do the three stages in order. Stop at the first wrong reading.

### Stage 1: no servos, no Pico

1. Pico out, no servos. Connect the board through its XT60 to a current-limited bench supply
   (6 V, 0.5 A) first, not the 20 A supply.
2. Expect: D2 red on, TP1 (V6S) 5.9 to 6.0 V, TP2 (5V) 4.8 to 5.0 V, under 30 mA.
3. Reverse polarity check: with the bench supply's clip leads (not the XT60) on the J1 pads the
   wrong way round for one second, D2 stays off and TP1 reads 0 V. Put them back.
4. Move to the 20 A supply through the fuse and XT60. Same readings. Press the e-stop: the
   supply goes off and TP1 falls to 0 V. Release, switch off with the rocker: same.

### Stage 2: Pico and one servo of each kind

1. Switch off. Plug in the Pico 2. Plug e-stop NC #2 into J25.
2. Switch on. TP3 (3V3) 3.3 V. Plug USB: the Pico enumerates (BOOTSEL to load
   `docs/handkit/firmware/handkit-fw-pico.uf2`).
3. Idle bus: J10 pin 3 to GND, about 3.3 V. Fans in J26 and J27: they spin at full speed until
   the firmware drives GP13, then follow the duty; the firmware reads about 2 tach pulses per
   turn on GP14 and GP16 (a stopped fan reads 0 rpm).
4. Switch off. Connect one STS3215 to J10. Switch on, measure the bus again and record it (above
   3.6 V means the servo pulls up to 5 V). Ping it: if it does not answer at all, see
   electrical.md section 5 (3.3 V drive level). Repeat with one SC09.
5. Give each servo its id (factory id 1), one servo on the bus at a time, ids 1 to 18 per SPEC
   section 6; SC09 on 1, 4, 7, 10, 14, STS3215 on the others. Label each servo.
6. Read ISENSE (TP5) with torque off: the zero offset. Load one STS3215 by hand at a low torque
   limit: TP5 rises by about 0.1 V per amp.

### Stage 3: all servos

1. Switch off. Plug every chain into its connector per the table below.
2. Switch on with the hand unloaded. Ping all 18 ids. Idle current about 0.6 A with the fans
   (0.06 V on TP5 above the zero). Read the temperature (register 63) of every servo: all near
   room temperature.
3. Move each joint through a small range, one at a time, then all together slowly.
4. Close the hand on a soft object with the firmware cap at 8 A, then 16 A. Watch ISENSE and TP1
   (above 5.5 V).
5. After 5 minutes of firm grasps (about 12 A), touch-test Q1's heatsink, the board around the
   shunts (back) and J1: warm is fine, too hot to hold is not. Read the servo temperatures again:
   with the fans on, every servo should stay well under 60 C (the firmware derates from there).

## Whole-hand wiring

![Wiring diagram](render/wiring.png)

| Board connector | Bus | Servo ids (SPEC section 6) | Joints and servo |
|---|---|---|---|
| J10 | fingers (UART0) | 2, 3 | index_mcp, index_pip (STS3215) |
| J11 | fingers (UART0) | 5, 6 | middle_mcp, middle_pip (STS3215) |
| J12 | fingers (UART0) | 8, 9 | ring_mcp, ring_pip (STS3215) |
| J13 | fingers (UART0) | 11, 12 | little_mcp, little_pip (STS3215) |
| J14 | thumb (UART1) | 13 | thumb_cmc_flex STS3215 |
| J15 | thumb (UART1) | 15, 16 | thumb_mcp, thumb_ip (STS3215) |
| J18 | thumb (UART1), palm cable | 1, 4, 7, 10, 14 | index_abd, middle_abd, ring_abd, little_abd, thumb_cmc_abd (SC09, in the palm) |
| J16 | wrist (PIO) | 17 | wrist_flex STS3215 |
| J17 | wrist (PIO) | 18 | wrist_dev STS3215 |
| J20..J24 | FSR | | thumb, index, middle, ring, little fingertip |
| J25 | e-stop NC #2 | | firmware stop input (GP6) |
| J26, J27 | fans 1, 2 | | 5 V 4-pin PWM fans; PWM GP13, tach GP14 (J26) and GP16 (J27) |
| J1 | 6 V in | | 12 AWG soldered, XT60, 20 A fuse at the supply |

- Chains: each servo has one 5264 lead; the next servo connects through the pass-through board
  shipped with the servo or a 5264 Y lead.
- FSR leads: solder the FSR tail to two 22 AWG wires with heat shrink, crimp a JST XH housing at
  the board end. Not polarised.
- Mount the board on four M3 nylon standoffs, 5 mm minimum, holes 4 mm from each corner.
