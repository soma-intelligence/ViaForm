# HandKit firmware bring-up

From a bare Pico 2 to the first grasp. Do the steps in order; each one assumes the previous one
passed. Nothing here was run on real hardware yet (see README.md, "Not verified").

## 0. Safety rules (read first, keep them for every session)

- **Hardware e-stop on the supply's AC side.** A latching mushroom switch with two NC contacts:
  NC #1, in series with the rocker in the live wire, cuts the AC input of the 6 V 20 A supply
  (electrical.md sections 1 and 4; mains wiring in a closed box, checked by someone qualified);
  NC #2 goes to J25 and GP6, the firmware e-stop input, which turns torque off within 4 ms. The
  firmware path is a second layer, not a replacement: it depends on the Pico running. The
  hardware path is slower (the supply output decays in tens of ms) but needs nothing else.
- **Current-limited bench supply for the first power-ups**: 6 V, limit 1 A for one SC09, 2.5 A
  for one STS3215 (about 2.2 A stall at 6 V), 3 A for a finger, raise to the 6 V 20 A supply
  only after section 7.
- **Never hold your fingers inside the hand, or between a finger and the palm, while the servo
  supply is on.** Tendon drives store energy; a wrong direction sign closes the finger at full
  torque. Use a pen or a foam block to test grips.
- Torque caps (`Config::torque_cap`, per mille): STS3215 flexors 509 peak (110 N on a 0.5 mm
  UHMWPE tendon, 7.5 mm spool, for at most 2 s) and 255 hold (`Config::hold_cap`, 55 N), SC09
  abductions 814 (direct linkage in the palm), wrist 600. Keep every cap at 250 until section 7
  passes (on an STS3215 flexor that is 54 N on the tendon, under the hold cap).
- Fans first (R3): both bay fans must spin before any long run; the firmware derates from 55 C
  and cuts a servo at 70 C, but it cannot cool anything without air (section 2, fan check).
- Test the watchdog (section 6) before the first grasp: unplug the USB cable while armed, the
  hand must hold 0.5 s then go limp.
- Wear safety glasses while tensioning tendons (a snapped UHMWPE line whips).

## 1. Flash the Pico 2

UF2 (no tools needed):

1. Hold BOOTSEL on the Pico 2, plug the USB cable into the Mac, release. A drive `RP2350`
   appears.
2. Drag `docs/handkit/firmware/handkit-fw-pico.uf2` onto it. The Pico reboots and the drive
   disappears.
3. The LED blinks slowly (mode Relaxed after the watchdog, since no host is talking yet), a
   serial port `/dev/cu.usbmodem*` appears (USB 1209:0001, "HandKit").

Rebuild the UF2 from source: see README.md ("Build"). With picotool installed
(`brew install picotool`), `picotool load -x target/.../handkit-fw-pico.elf` also works, and a
debug probe (`probe-rs download --chip RP235x`) as well.

## 2. Wiring check (servo power off)

Pin map (`docs/handkit/pcb/electrical.md` section 2, mirrored in
`handkit/fw-pico/src/board.rs`). Three buses, each through one 74HC126 gate (active-high
enable, direction high = transmit) and a 100 ohm series resistor from the gate output to the
bus line (R2; was 220 ohm), with a 10 k pull-up to 3.3 V on the line:

| Pico pin | Signal |
|---|---|
| GP0 UART0 TX | fingers bus (ids 2, 3, 5, 6, 8, 9, 11, 12 on J10..J13: the 8 finger STS3215), gate 1 input, 100 ohm to the line |
| GP1 UART0 RX | fingers bus line through 1 k |
| GP2 | fingers bus direction, high = transmit |
| GP8 UART1 TX | thumb bus (ids 13, 15, 16 STS3215 on J14, J15; the 5 palm SC09 ids 1, 4, 7, 10, 14 on the 900 mm J18 lead through the wrist), gate 2 input, 100 ohm to the line |
| GP9 UART1 RX | thumb bus line through 1 k |
| GP7 | thumb bus direction |
| GP10 PIO0 SM0 | wrist bus (ids 17-18, 2 STS3215), gate 3 input, 100 ohm to the line |
| GP11 PIO0 SM1 | wrist bus line through 1 k |
| GP12 | wrist bus direction |
| GP3, GP4, GP5 | 4051 S0, S1, S2 |
| GP26 ADC0 | 4051 common, FSR dividers (FSR 400 to 3.3 V, 10 k to GND): Y0 thumb, Y1 index, Y2 middle, Y3 ring, Y4 little |
| GP27 ADC1 | servo supply divider 22 k / 10 k |
| GP28 ADC2 | supply current: MCP6002 gain 40 on two 5 mOhm shunts in parallel (2.5 mOhm), 0.1 V/A, 8.06 mA per count, 33 A full scale |
| GP6 | e-stop second contact (NC #2) via J25: normally closed to GND, 10 k pull-up; high = stop |
| GP13 | both fans' PWM (J26, J27 pin 4), 25 kHz |
| GP14 | fan 1 tach (J26 pin 3), Pico pull-up, 2 pulses per turn |
| GP16 | fan 2 tach (J27 pin 3), same |
| GP25 | LED |
| GP17 to GP22 | free |

Checks with a multimeter, servo supply off: GP2, GP7 and GP12 idle low (receive). With the
servo supply on and nothing moving, ADC2 sits at the amplifier offset (the firmware averages 64
readings at start-up, before it enables torque, and subtracts it; do not move the hand while
the Pico boots). Pressing each FSR raises its mux channel (STATE.fsr above 600 counts for a
firm finger press). Opening the J25 loop (unplug it) sets STATE flag ESTOP_INPUT and mode
Estop.

ISENSE check (electrical.md section 9): with a clamp meter or the bench supply's readout on
the + lead, load the servos (hold a blocked joint against its stop, raise the cap) and measure
GP28 against GND. Above the offset it must read 0.1 V per amp, i.e. `offset + amps x 1000 /
8.06` ADC counts:

| Supply current | ADC2 above offset | Counts above offset |
|---|---|---|
| 2 A | 0.20 V | 248 |
| 8 A | 0.80 V | 993 |
| 16 A (the firmware cap) | 1.60 V | 1,985 |

Fan check (R3): at power-up, before any servo temperature is read, both fans run at 100 %;
with the servos idle (about 25 C) they drop to 30 %. THERMAL frames (10 Hz) show `fan_duty` and
both `fan_rpm`: a 40 mm 5 V fan at 100 % reads several thousand rpm; a fan unplugged or blocked
reads 0 and, once the duty is above 50 %, raises FAULT fan (code 9, servo field = fan number)
after 2 s. To see it, unplug J27 while the duty is above 50 % (the hottest servo at 45 C or
more, after a few minutes of held grasps in section 7).

Do the 2 A point here on the bench supply; the 8 and 16 A points need the 6 V 20 A supply and
full caps, so do them during section 7. A reading off by more than about 5 % means a wrong
shunt or gain resistor (or an R1 board at 0.2 V/A: set `Config::isense_mv_per_a` = 200).

## 3. Assign servo ids, one servo at a time

Every new SC09 and STS3215 ships as id 1. Connect ONE servo to its bus (other connectors
empty), servo supply on. Each id answers only on its bus (R3 table, `bus::OF_SERVO` in
fw-core): a servo plugged into the wrong bus shows as FAULT no-reply. The id also decides the
series (`is_sts` in fw-core), so a servo of the wrong series on an id moves wrong (wrong scale
and byte order) even though it answers:

| Id | Joint | Series | Bus | Where |
|---|---|---|---|---|
| 1, 4, 7, 10 | index, middle, ring, little abd | SC09 | thumb (J18 palm lead) | palm, pushrod to the MCP yoke |
| 2, 5, 8, 11 | index, middle, ring, little mcp | STS3215 | fingers | forearm |
| 3, 6, 9, 12 | index, middle, ring, little pip | STS3215 | fingers | forearm |
| 13 | thumb_cmc_flex | STS3215 | thumb | forearm |
| 14 | thumb_cmc_abd | SC09 | thumb (J18 palm lead) | thenar, direct |
| 15, 16 | thumb_mcp, thumb_ip | STS3215 | thumb | forearm |
| 17, 18 | wrist_flex, wrist_dev | STS3215 | wrist | forearm |

1. `PING` broadcast (`FF FF FE 02 01 FE`) or PING id 1: note the replying id.
2. Unlock EEPROM: `WRITE lock = 0` (SC09: address 48; STS3215: address 55).
3. `WRITE id (address 5) = n` from the table (same address on both series).
4. Lock again on the new id: `WRITE lock = 1` (48 or 55, as in step 2).
5. PING the new id, label the cable with id and series, unplug, next servo.

Id, lock and baud are one-byte registers, so the packets are the same on both series apart from
the lock address. The baud register (address 6) must read 0 = 1 Mbps on both (the factory
default; write 0 with the EEPROM unlocked if not). Two-byte registers differ: the SC09 speaks
the SCS protocol, big-endian, 1024 counts over 300 deg (centre 512); the STS3215 speaks the
STS protocol, little-endian, 4096 counts over 360 deg (centre 2048). In the Feetech FD software
pick the matching protocol (SCS for the SC09, STS/SMS for the STS3215) or the position and
torque values read as garbage.

The host tool for this is the ViaForm robot link in mode A (robot-protocol.md section 3.4) or
the Feetech FD software through a USB bus adapter; the HandKit firmware itself does not write
ids. It never writes EEPROM except the SC09 max torque register (16), which it writes with the
lock flag left on, so it is not persisted; on the STS3215 it writes the RAM torque limit (48).

## 4. Calibrate each servo (centre, direction, offset), tendons not attached

For each id, torque off, spool fitted without tendons:

1. Centre: the firmware maps spool angle 0 to count 512 (SC09) or 2048 (STS3215). Mount the spool so
   its tendon anchor hole points along the finger axis when the servo reads its centre count
   (READ present position, address 56). If the spline does not allow it, note the residual
   count difference as `offset_counts[id - 1]`.
2. Direction: pulling the flexor (finger closing) must increase the spool angle. Turn the spool
   by hand in the flexion direction and read the counts: if they decrease, set
   `dir[id - 1] = -1`.
3. Wrist: with the hand straight (0 deg flexion and deviation), read ids 17 and 18 and store the
   difference to 2048 as their offsets; check the sign by flexing the wrist.
4. Write the values into `Config` (`handkit/fw-core/src/lib.rs`, `Config::default` or a board
   specific constructor), rebuild, reflash, and check with STATE.q that every joint reads 0 within
   1 deg in the straight pose.

## 5. Zero the spools and tension the tendons

1. Arm the hand at torque cap 250, send JOINTS with every joint 0 (straight hand, PIPs at their
   1 deg soft limit). Every spool now sits at its calibrated zero.
2. Torque off (ARM 0). Thread each closed loop: flexor in the palmar groove, extensor in the
   dorsal groove, both through their PTFE sheaths, knot into the phalanx pocket.
3. Pretension: wind the loop until the finger stays straight when pushed lightly from either
   side and the line twangs, about 10 N (SPEC section 4R antagonist pretension; a luggage scale
   on a loop of line). Keep both
   sides of the loop equal: a slack extensor makes the finger lag when opening.
4. Lock the line in the spool clamp, cut the tail. Repeat per loop (11 flexor loops; R3
   abductions are pushrods and the wrist a direct horn, so they have none).
5. Abduction linkage: with the abduction at 0 (servo at 512), set the pushrod length so the
   finger points straight; send a 10 deg abduction and check the finger moves 10 deg (the
   firmware assumes horn arm = yoke arm, ratio 1). Then sweep the abduction through its range
   with the MCP and PIP held at 30 deg: neither may move (the MCP and PIP tendons cross on the
   abduction axis idlers, so there is no coupling to cancel).
6. Check the coupling: flex the MCP alone by JOINTS (mask on the MCP); the PIP must stay
   straight. If the PIP bends, lower `cross_coupling` toward the measured ratio (default 1.0
   assumes the PIP loop wraps the MCP pulley at the same 7 mm radius as the MCP loop; the
   thumb IP loop wraps the 7 mm thumb MCP pulley the same way).

## 6. Watchdog and e-stop tests (before any grasp)

1. Arm, send PING at 10 Hz, stop sending: within 100 ms the STATE flag WATCHDOG_HOLD appears,
   0.6 s after the last frame the hand goes limp (WATCHDOG_RELAXED, mode Relaxed). Resume PING:
   the hand stays limp until ARM 1.
2. Unplug the USB cable while armed: same result (the Pico is powered from the 5 V buck, not
   from USB, so it keeps running).
3. Firmware path alone: with the supply on and armed, unplug J25 (opens NC #2, GP6 goes high):
   all servos limp in under 4 ms (two ticks), mode Estop. ARM is refused (FAULT 6). Plug J25
   back, CLEAR, ARM: torque back without a jump.
4. Both paths: press the mushroom e-stop while armed. NC #2 drops torque within 4 ms (mode
   Estop) and NC #1 opens the supply's AC input; the 6 V rail decays in tens of ms and the
   firmware then raises FAULT no-reply for every id within 10 ms (if the Pico stays powered).
   Release the e-stop: the supply comes back but nothing moves until CLEAR and ARM 1.
5. Hardware path alone: cut the supply with the rocker while armed (same mains line as NC #1):
   the hand goes limp as the rail decays, FAULT no-reply follows; nothing moves on power-up
   again until ARM 1.

## 7. First motions, one joint at a time

1. Torque cap 250. JOINTS with a single mask bit, 10 deg steps, wait for STATE.q to follow
   (the joint estimate must match the target within 2 deg).
2. Every joint through its range at 30 deg/s steps (JOINTS at 50 Hz). Watch for tendon slip
   (estimate lags target, load rises), sheath rubbing (load high without contact), and a
   loose spool clamp.
3. Switch to the 6 V 20 A supply. Raise the caps to the defaults (509 peak and 255 hold on the
   STS3215 flexors, 814 SC09 abductions, 600 wrist). Check a flexor's pull with a luggage scale
   on the tendon, finger blocked: at most 110 N at full strength, dropping to 55 N or less 2 s
   later (THERMAL `hold_mask` shows the servo); at the fingertip expect 8 to 12 N in a curled
   grasp (SPEC section 4R). Release and wait 2 s before the next full squeeze. Do the 8 A and
   16 A ISENSE points of section 2 now.
4. Heat check: hold a firm grasp at the hold cap for 10 minutes with the fans on and watch the
   THERMAL `temp_c`: the flexors should settle well under 55 C (the SO-ARM100 settled at 48 C
   at 15 kg cm without a fan, rule D3). If any reaches 55 C, the THERMAL flag DERATING appears
   and the cap falls (half at 60 C); look at the airflow before raising anything.
5. Preshape, then GRASP Close at speed 0.2 and strength 0.5 on a foam ball held by a stand,
   then Release. Then speed 1.0.
6. CATCH with `fire_at_host_us` 200 ms ahead, verify the close starts on time (STATE.state
   switches to Close; with PING round trips below 1 ms the offset error is below 1 ms).
7. For catches, set POSES so the preshape leaves only the last 30 to 40 deg of MCP travel
   (SPEC 4S) and keep `speed` at or under 270 deg/s / (MCP travel x 10 / s): 0.77 for 35 deg
   (fw-core `max_close_speed`). A faster speed only saturates the servos (protocol.md
   section 5).
8. CATCH 200 ms ahead again and tap a fingertip pad (or push a finger closed) right after
   sending it: the close starts at once and STATE flag FIRED_BY_CONTACT (bit 13) is set. Then
   CATCH with `wrist_q8` 64 and `soft_10ms` 15: the wrist gives way for 150 ms after the fire,
   then stiffens back to its cap.

## 8. Fault triage

| Symptom | Likely cause |
|---|---|
| FAULT no-reply for one id | id wrong, cable, or that servo's supply |
| FAULT no-reply for all ids | servo supply off, direction pin polarity (GP2 must be high only while sending), baud not 1 Mbps |
| Joint jumps or moves to a wild angle on arm | servo of the wrong series on that id (SC09 where an STS3215 belongs or the reverse) |
| Catch fires early with nothing touching | `fsr_threshold`, `catch_load_trigger` or `catch_wrist_trigger` too low for the preshape loads |
| CURRENT_LIMIT during a normal grasp | ISENSE offset or scale (section 2), or a stalled servo |
| Joint moves the wrong way | `dir` sign |
| Joint reads a constant offset | `offset_counts` |
| PIP bends when the MCP moves alone | `cross_coupling` |
| LOAD_SPIKE without contact | tendon too tight or sheath friction |
| SUPPLY_LOW | 6 V supply sagging under load: 12 AWG leads, XT60 seated, bulk capacitors |
| FAULT no-reply for all five abductions only | the J18 palm lead (900 mm through the wrist) or the first palm SC09's pass-through |
| Grip weakens after 2 s of a hard squeeze | the 55 N hold cap (THERMAL `hold_mask`), by design |
| THERMAL DERATING during normal use | fans (FAN_STALL, `fan_rpm`), blocked grilles, or a tendon too tight |
| FAULT overheat for one id, that servo limp | it read 70 C; let it cool under 65 C, then ARM 0 and ARM 1 |
| FAULT fan (9) | that fan's connector, tach wire, or a blocked fan |
