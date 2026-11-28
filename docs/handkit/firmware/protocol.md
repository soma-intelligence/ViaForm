# HandKit host protocol and control loop

R5 note (2026-11-27): this page is the R3 protocol (frame VER 1, Feetech servos). The R5 host link (version 5) and the RS-485 driver bus are in `protocol-r5.md`.

Version 1 (frame VER = 1), firmware 0x0003 (SPEC revision R3), 2026-11-26. Implemented by `handkit/fw-core` (`host` module and
`Firmware`), run on the Pico 2 by `handkit/fw-pico` and in the simulator's software-in-the-loop
harness. Anything here that differs from the code is a bug in one of the two.

## 1. Transport

USB CDC ACM (virtual serial port) between the host (Mac) and the Pico 2. The baud rate set by
the host is ignored. The firmware reads 64-byte USB packets, stamps each with the firmware
clock on arrival, and hands them to `Firmware::on_host_bytes`. Outgoing bytes are a plain byte
stream; frames may be split over USB packets.

USB identity: VID 0x1209 (pid.codes), PID 0x0001 (the pid.codes test PID, to replace before kits
ship), manufacturer "ViaForm", product "HandKit".

## 2. Frame

Same layout as `docs/specs/robot-protocol.md` section 4 without the 16-byte MAC:

```
MAGIC 0x56 0x46 | VER u8 = 1 | TYPE u8 | SEQ u16 | LEN u16 | PAYLOAD (LEN bytes) | CRC16 u16
```

- All multi-byte fields little-endian (header, payload, CRC).
- CRC-16/CCITT-FALSE: poly 0x1021, init 0xFFFF, no reflection, no final xor (check value of
  "123456789" = 0x29B1), over every byte from MAGIC to the last PAYLOAD byte.
- SEQ: sender's counter, wraps. The firmware does not reject repeats or gaps; it keeps the last
  SEQ for diagnostics. Its own frames carry its own counter.
- LEN above 128 is treated as noise.
- Resynchronisation: on a bad MAGIC, VER, LEN or CRC, or a payload whose size does not match its
  TYPE, the receiver drops the first buffered byte and scans again, so it locks onto the next
  valid frame.

Decision (recorded): no HMAC on this link. It is a wired USB cable from the host that also
powers the controller; robot-protocol.md's pairing and HMAC protect the Wi-Fi bridge (mode B).
A HandKit over Wi-Fi would add the MAC field back.

## 3. Types and payloads

`q` values are joint angles in milliradians (i16), in SPEC joint order (22 joints):
`wrist_flex, wrist_dev, index_abd, index_mcp, index_pip, index_dip, middle_abd, middle_mcp,
middle_pip, middle_dip, ring_*, little_*, thumb_cmc_flex, thumb_cmc_abd, thumb_mcp, thumb_ip`.
Servo arrays are in bus id order 1..18 (SPEC section 6). FSR order: thumb, index, middle, ring,
little. Times `host_us` are the host clock in microseconds modulo 2^32.

| TYPE | Name | Dir | Payload (bytes) |
|---|---|---|---|
| 0x01 | HELLO | both | fw_version u16, n_servos u8 (3). Host sends any values; firmware answers with its own (version 0x0003, 18) |
| 0x02 | ARM | host | enable u8 (1): 1 torque on, 0 torque off |
| 0x03 | JOINTS | host | host_us u32, mask u32 (bit j = joint j), q i16 x 22 (52) |
| 0x10 | STATE | fw | fw_us u32, state u8, flags u16, q i16 x 22, load i16 x 18, fsr u16 x 5 (97) |
| 0x11 | THERMAL | fw | fw_us u32, temp_c u8 x 18, fan_rpm u16 x 2, fan_duty u8, derate_q8 u8 x 18, hold_mask u32, flags u16 (51) |
| 0x20 | ESTOP | host | none |
| 0x21 | CLEAR | host | none |
| 0x30 | FAULT | fw | code u8, servo u8 (bus id, 0 = not tied to one servo) (2) |
| 0x40 | PING | both | host_us u32 (4). Firmware echoes it unchanged (round trip time on the host) |
| 0x50 | GRASP | host | host_us u32, mode u8, speed u8, strength u8 (7) |
| 0x51 | CATCH | host | host_us u32, fire_at_host_us u32, speed u8, strength u8, wrist_q8 u8, soft_10ms u8 (12) |
| 0x52 | POSES | host | preshape q i16 x 22, close q i16 x 22 (88) |

Mode codes (GRASP.mode, STATE.state): 0 Open, 1 Preshape, 2 Close, 3 Hold, 4 Release,
5 Relaxed, 6 Estop. `speed` and `strength` are fractions times 255 (255 = 1.0).

CATCH.wrist_q8: torque limit of the two wrist servos during the soft window, fraction of their
cap times 255 (255 = no change). CATCH.soft_10ms: soft window length from the fire, in 10 ms
units (0 = none, at most 2.55 s). The window lets the wrist give way on the impact (section 5).

STATE frame length: 8 + 97 + 2 = 107 bytes (unchanged by R3). THERMAL frame length: 8 + 51 +
2 = 61 bytes, sent at 10 Hz (`Config::thermal_every` = 50 ticks, on the 25th tick of each 50 so
it does not share a tick with a STATE frame).

THERMAL (R3, section 6c): `temp_c` present temperature of each servo in C, bus id order, 0 = not
read yet; `fan_rpm` last tach reading of fan 1 (GP14) and fan 2 (GP16), 0 before the board
reported any; `fan_duty` the GP13 PWM duty in percent; `derate_q8` the thermal cap multiplier of
each servo times 255 (255 = full cap, 128 = half, 64 = a quarter, 0 = cut at the cutoff);
`hold_mask` bit i set when servo index i (id i + 1) is clamped to its hold cap because its 2 s
peak budget is spent; `flags`: 0 FAN1_STALL, 1 FAN2_STALL, 2 FAN_RPM_VALID (the board sent tach
readings), 3 DERATING (any `derate_q8` under 255), 4 THERMAL_OFF (a servo cut at 70 C),
5 HOLD_LIMIT (`hold_mask` not zero).

STATE.load: present load of each servo, 0.1 % of full torque, signed (sign-magnitude bit 10 on
the bus, decoded). STATE.q: joint estimate from the last servo feedback (DIPs derived).
STATE.fsr: raw 12-bit ADC counts.

FLAGS bits: 0 ARMED, 1 WATCHDOG_HOLD, 2 WATCHDOG_RELAXED, 3 ESTOP_LATCHED, 4 ESTOP_INPUT,
5 LOAD_SPIKE (any |load| above 90 %), 6 NO_REPLY, 7 CLAMPED (last joint command clipped by the
soft limits), 8 CLOCK_SYNCED, 9 CATCH_PENDING, 10 SUPPLY_LOW (below 5.2 V), 11 CONTACT (any FSR),
12 CURRENT_LIMIT (the supply current limiter is scaling the torque limits down, section 6b),
13 FIRED_BY_CONTACT (the last Catch fired early on a sensed contact, not at its scheduled time;
cleared by the next CATCH, section 8), 14 FAN_STALL (a fan stalled, section 6c), 15 THERMAL (some
servo runs under its full cap: thermal derating, the 2 s peak budget spent, or a servo cut at
the cutoff; the THERMAL frame says which).

FAULT codes: 1 overheat, 2 overload, 3 voltage, 4 no reply, 5 watchdog, 6 e-stop (also the
answer to an ARM refused while e-stopped), 7 bad frame (reserved), 8 overcurrent (the supply
current limiter started scaling, section 6b), 9 fan (servo field = fan 1 or 2: stalled,
section 6c). Overheat (1) comes from the servo's own status error bit and, in R3, also from the
firmware when a servo reads 70 C or more (it then turns that servo's torque off, section 6c).
Faults are sent once per rising edge.

## 4. Mapping and limits

Joint targets go through `mapping::clamp_joints` (SPEC section 3 range minus 1 deg on each side;
so the PIP lower limit is +1 deg and the "zero" open pose has PIPs at 1 deg) and DIP = 0.75 PIP,
then `joint_to_spool` and `spool_to_counts`:

Revision R3 (SPEC sections 4R and 4S, `mapping.rs`): every finger and thumb flexion servo
(STS3215, forearm) turns a 7.5 mm radius spool; joint pulleys MCP 7 mm, PIP 6 mm, DIP coupling
4.5 mm (4.5 / 6 = 0.75), thumb CMC flexion 7 mm, thumb MCP 7 mm, thumb IP 6 mm. A direct loop
gives `spool = q * r_joint / r_spool`:

- finger abd and thumb cmc_abd (R3): `servo = q`. The 5 SC09 sit in the palm and drive the 4
  finger abductions by a ball-link pushrod to the MCP yoke and the thumb CMC abduction directly
  in the thenar; no abduction tendon (`mapping::ABD_JOINT_PER_SERVO` = 1). Assumption, recorded:
  the servo horn arm equals the yoke arm (a parallelogram); an unequal pair makes the ratio the
  arm ratio and adds a small nonlinearity, to measure on the first build. R2's 5 mm abduction
  pulley (`PULLEY_ABD_MM`) is gone.
- No abduction coupling: the MCP pair runs on 7 mm pulleys with equal 3.5 mm idlers on the
  abduction axis (rule C12, `mapping::IDLER_ABD_MM`), so abduction changes neither the MCP nor
  the PIP tendon length.
- finger mcp, thumb cmc_flex and thumb mcp: `spool = 7 q / 7.5`
- finger pip: `spool = (6 q_pip + c * 7 q_mcp) / 7.5`; thumb ip: `spool = (6 q_ip + c * 7
  q_thumb_mcp) / 7.5`. `c = cross_coupling` (default 1.0): the PIP (thumb IP) loop also wraps
  the 7 mm MCP (thumb MCP) pulley, so it picks up the MCP angle at the MCP loop's own ratio;
  SPEC 4S keeps cancelling this MCP coupling in firmware (rule C12). The goal sent each tick
  cancels the coupling on the measured MCP, not on the MCP target
  (`Config::coupling_from_measured`, default true, 2026-11-26 sim pass): `spool_pip_goal =
  (6 q_pip_target + c * 7 q_mcp_measured) / 7.5`, i.e. the map above plus `c * (spool_mcp_measured
  - spool_mcp_goal)`, with the MCP spool angle read on the previous tick (target used while the
  MCP servo has not answered yet). With the target only, a PIP whose MCP lags its target (an MCP
  held back by the ball during a closure) curls past its own target by `7/6` of the MCP lag; in
  the simulator that cost 12 points of catch rate (SIL 35 % vs 48 % with the hand driven directly)
- wrist: `spool = q` (direct horn)
- `counts = centre + dir * spool * counts_per_rad + offset`, rounded half away from zero,
  clamped, in the servo's series (`Config::series`, `is_sts`). SCS (SC09, the 5 abductions):
  1024 counts over 300 deg, centre 512, max 1023. STS (STS3215, the 11 flexion axes and the 2
  wrist axes): 4096 over 360 deg, centre 2048, max 4095.

## 5. Grasp state machine

Commands are accepted only while armed, not e-stopped and not in the watchdog hold, except
HELLO, PING, POSES, ARM, ESTOP, CLEAR, GRASP(Relaxed) and GRASP(Estop).

| Event | Effect |
|---|---|
| GRASP Open | mode Open: targets = clamped zero pose, torque limit = cap |
| GRASP Preshape | mode Preshape: targets = preshape pose, torque limit = cap |
| GRASP Close | fire now: `t_fire` = arrival time of the frame, mode Close |
| CATCH | mode Preshape now; fire when the firmware clock reaches `fire_at_host_us` mapped to firmware time, or earlier on a sensed contact inside the contact window (section 8); from the fire, the wrist runs at `wrist_q8` of its cap for `soft_10ms` |
| Close ramp done | mode Hold, same targets, same torque limit |
| GRASP Hold | freeze the targets |
| GRASP Release | ramp from the targets of that moment to preshape over 0.3 s, then mode Open (targets = clamped zero), torque limit back to cap |
| GRASP Relaxed, ARM 0 | torque off (broadcast), mode Relaxed |
| GRASP Estop, ESTOP | as the e-stop input (section 7) |
| JOINTS | in Open, Preshape and Hold only (ignored during the Close and Release ramps): joints whose mask bit is set take the new value; DIP bits are ignored (DIPs derived); clamped |
| POSES | replaces the preshape and close poses (clamped); the defaults are below |
| ARM 1 | if not armed: targets = joint estimate (no jump), torque on at the next tick; mode Hold |

Closure ramp (the simulator's direct path uses exactly this):

```
a(t)      = clamp((t - t_fire) * speed * 10 / s, 0, 1)     speed = speed_q8 / 255
target(t) = preshape + (close - preshape) * a(t)            per joint, then clamp, DIP = 0.75 PIP
torque    = round(strength * cap) per hand servo            strength = strength_q8 / 255
wrist     = round(wrist * cap) while t < t_fire + soft,     wrist = wrist_q8 / 255,
            round(cap) otherwise                            soft = soft_10ms * 10 ms (Catch only)
```

Grasp strength scales the 16 hand servos only; the wrist keeps its cap except during a Catch's
soft window. `cap` here is the servo's effective cap (section 6c: its configured cap, clamped to
the hold cap once the 2 s peak budget is spent, times the thermal multiplier, 0 when cut at
70 C). The current limiter scale (section 6b) multiplies every value, which never exceeds the
effective cap. Configured caps (`Config::torque_cap`, per mille of full torque): STS3215
flexors 509 (the 110 N peak tendon cap on the 7.5 mm spool = 0.825 N m of the datasheet stall
16.5 kg cm = 1.62 N m at 6 V, rule H3), hold cap 255 (55 N), SC09 abductions 814 (R3: no tendon;
kept as a gear and ball-link protection at 81 % of stall), wrist STS3215 600.

Speed 1.0 closes in 0.1 s. `t` is the tick time (`Inputs::now_us`), evaluated every 2 ms.

Catch speed guidance (SPEC 4S speed rule): the ramp covers the whole preshape to close travel in
`0.1 s / speed`, whatever that travel is; nothing in fw-core assumes a fixed travel. The STS3215
flexor reaches about 270 deg/s at the MCP (42 rpm no load at the spool x 7.5 / 7,
`MCP_MAX_DEG_S`), so a command faster than the servo only saturates it and the ramp runs ahead
of the fingers. Preshape early (the catch's PRESHAPE, as soon as the throw is seen) and leave
only the last 30 to 40 deg of MCP travel for the Close; then pick `speed <= 270 deg/s / (MCP
travel x 10 / s)`: 35 deg allows 0.77, 40 deg 0.675, 30 deg 0.9. `max_close_speed(pre, close)`
returns that limit for the current poses (default poses, 55 deg of MCP travel: 0.49).
Release ramp: `target = from + (preshape - from) * clamp((t - t_release) / 0.3 s, 0, 1)`.

Default poses (degrees; DIP = 0.75 PIP): preshape: fingers abd 0, mcp 20, pip 20; thumb
cmc_flex 20, cmc_abd 45, mcp 10, ip 10; wrist 0. Close: fingers mcp 75, pip 90; thumb cmc_flex
40, cmc_abd 60, mcp 40, ip 50; wrist 0.

## 6. Tick (500 Hz) and bus budget

The carrier board has three half-duplex buses (docs/handkit/pcb/electrical.md sections 2 and
6), each with its own UART and direction pin: fingers (UART0 GP0/GP1, direction GP2), thumb
(UART1 GP8/GP9, direction GP7) and wrist (PIO0 UART GP10/GP11, direction GP12). Every tick
queues its bus work per bus, then runs the three queues side by side: each bus starts its next
transaction as soon as its previous one completed, and the tick waits until all three are done
(fw-core `Port`, non-blocking start and poll). A broadcast goes out on each bus.

Bus membership (R3, `bus::OF_SERVO` and `bus::SERVOS` in fw-core, the board lead's table): the
five SC09 moved into the palm and share the thumb bus's 900 mm J18 lead through the wrist.

| Bus | Servo ids | Series |
|---|---|---|
| Fingers (UART0) | 2, 3, 5, 6, 8, 9, 11, 12 (MCP and PIP flexors, forearm) | 8 STS3215 |
| Thumb (UART1) | 13, 15, 16 (thumb CMC flexion, MCP, IP, forearm); 1, 4, 7, 10, 14 (finger abductions and thumb CMC abduction, palm) | 3 STS3215 + 5 SC09 |
| Wrist (PIO0) | 17, 18 | 2 STS3215 |

SC09 speak the SCS protocol (big-endian), the STS3215 the STS protocol (little-endian); a
SYNC_WRITE that mixes them puts each servo's 2 bytes in its own order.

Each 2 ms tick, in this order:

1. E-stop: if the e-stop input is pressed or an ESTOP frame arrived since the last tick and the
   e-stop is not latched yet: broadcast `WRITE torque_enable(40) = 0` three times on each bus,
   latch.
2. Pending disarm: broadcast torque off once on each bus.
3. Watchdog (section 7).
4. Catch trigger, then ramps and targets (section 5).
5. Supply current limiter (section 6b), then the tendon peak budget, thermal derating and
   cutoff, fan duty and fan stall (section 6c), all on the feedback of the previous tick.
6. If armed, on each bus: the torque-limit SYNC_WRITEs to the servos whose value changed, one
   per series present among them (SCS address 16, big-endian; STS address 48, little-endian;
   SCS first), then ONE SYNC_WRITE of goal position (address 42, 2 bytes, each servo in its own
   byte order) to all the bus's servos, then the torque-on broadcast if an ARM is pending (and
   right after it the torque-off of any servo still cut by heat). Then, armed or not, a
   SYNC_WRITE `torque_enable(40) = 0` (1 byte, no reply) to the servos cut at the temperature
   cutoff since the last tick.
7. Feedback, 8 bytes from address 56 (present position 56, speed 58, load 60, voltage 62,
   temperature 63, the same addresses on both series): on each bus one SYNC_READ of all its
   STS3215 (`Config::sync_read_sts`, default true), then `Config::read_group[bus]` single READs
   round robin over its SC09 (SYNC_READ is not confirmed on the SCS0009). Defaults
   `read_group` = [8, 3, 2]: the fingers bus has no SC09 (one SYNC_READ of 8, 500 Hz each), the
   thumb bus reads its 3 STS3215 every tick (500 Hz) and 3 of its 5 SC09 per tick (ids 1, 4, 7,
   then 10, 14, 1, ...: 300 Hz each), the wrist both (500 Hz). If the bus's planned wire time
   with its reads would pass `BUS_BUDGET_US` (1,900 us: 100 us of the 2 ms kept for the loop),
   the bus skips its reads on that tick and the round robin does not advance; a skipped read
   is not a miss.
8. FSR contacts (`raw > fsr_threshold`, default 600), load spike, supply check.
9. STATE every `telemetry_every` ticks (default 5, i.e. 100 Hz), and at once on an e-stop;
   THERMAL every `thermal_every` ticks (default 50, 10 Hz).

Bus time at 1 Mbps (10 us per byte, 8N1, 20 us return delay per reply), per bus. A SYNC_WRITE
of 2-byte values to n servos is 8 + 3 n bytes; a READ is 8 bytes out and a 14-byte reply
(80 + 140 + 20 = 240 us); a SYNC_READ of n servos is 8 + n bytes out and n replies of 14 bytes
(each 140 + 20 = 160 us):

| Bus | Goals SYNC_WRITE | Reads per tick | Steady tick |
|---|---|---|---|
| Fingers (8) | 8 + 8 x 3 = 32 bytes, 320 us | SYNC_READ of 8 STS: 160 + 8 x 160 = 1,440 us | 1,760 us |
| Thumb (8) | 32 bytes, 320 us | SYNC_READ of 3 STS: 110 + 3 x 160 = 590 us; 3 SC09 READs: 3 x 240 = 720 us | 1,630 us |
| Wrist (2) | 8 + 2 x 3 = 14 bytes, 140 us | SYNC_READ of 2 STS: 100 + 2 x 160 = 420 us | 560 us |

These are the board lead's numbers (electrical.md section 6). Ticks that also change torque
limits (the fire of a grasp below full strength, the current limiter, the 2 s peak budget, a
thermal step):

| Bus | Limits SCS (addr 16) | Limits STS (addr 48) | Goals | With reads | Result |
|---|---|---|---|---|---|
| Fingers, all 8 change | none | 8 STS: 32 bytes, 320 us | 320 us | 2,080 us | reads skipped: 640 us |
| Fingers, 1 changes | none | 1 STS: 11 bytes, 110 us | 320 us | 1,870 us | reads kept |
| Thumb, all 8 change | 5 SC09: 23 bytes, 230 us | 3 STS: 17 bytes, 170 us | 320 us | 2,030 us | reads skipped: 720 us |
| Thumb, one series changes | 230 or 170 us | | 320 us | 1,860 or 1,800 us | reads kept |
| Wrist (soft window start or end) | none | 2 STS: 14 bytes, 140 us | 140 us | 700 us | reads kept |

So every bus stays under 2,000 us on every tick (at most 1,870 us with reads, the planned time
is checked against 1,900 us before the reads are queued). The emulator in fw-core measures
exactly these numbers (tests `one_tick_bytes_and_budget`, `grasp_cycle_with_catch_and_clock_offset`,
`tendon_peak_2_s_then_hold_cap`), and `Firmware::bus_time_us` reports the planned time of the
last tick per bus.

### 6b. Supply current limiter

R2 runs every servo from one 6 V 20 A supply (electrical.md sections 3 and 4): a full squeeze
at the 110 N tendon cap draws about 17 A, 19.2 A with both wrist servos stalled, and a stall of
every servo 33.6 A. The board measures the total servo current on ADC2 (GP28): MCP6002 gain 40
on two 5 mOhm low-side shunts in parallel (2.5 mOhm) = 0.1 V/A (`Config::isense_mv_per_a` =
100), 8.06 mA per count, 33 A full scale (R1 was 0.2 V/A, 16.5 A); the zero-current reading is
averaged at start-up before torque is enabled (`Inputs::current_ma`, fw-core `isense_ma`).
Each tick the limiter allows `current_peak_ma` (18 A) for up to `current_peak_us` (1 s) of time
above the cap, then `current_cap_ma` (16 A; the 20 A fuse and Q1's heatsink are sized to it,
SPEC section 4R). Above the allowed current the torque limits of every servo are scaled at
once by allowed / measured (never below
`current_min_scale` = 25 % of the cap); below it the scale recovers by 2 % per tick. The scale is
quantised to 1/64 so the torque-limit registers are rewritten only on a real change. Starting
to scale sends FAULT overcurrent once and sets the CURRENT_LIMIT flag while it lasts. A
`current_ma` of 0 means not measured and leaves the limiter off.

### 6c. Tendon force caps, thermal derating, fans (R3)

**Peak and hold (SPEC 4S, rule C2).** A tendon may carry 110 N for at most 2 s, and 55 N
sustained. Per flexor STS3215 (finger MCP and PIP, thumb CMC flexion, MCP and IP; not the
wrist): `torque_cap` = 509 per mille (110 N x 7.5 mm = 0.825 N m of the 1.62 N m datasheet
stall), `hold_cap` = 255 (55 N x 7.5 mm = 0.4125 N m). Each tick, with the servo's latest
|present load| (per mille of stall; 1 per mille = 0.216 N on the tendon):

- above the hold cap: the budget `over` grows by the tick time (at most `peak_us` = 2 s);
  at or under it: `over` shrinks by the tick time (recovers at the same rate, floor 0);
- `over` reaching 2 s clamps the servo's cap to the hold cap (`hold_mask` bit, flag THERMAL);
- while clamped, the load counts as above when it is over 90 % of the hold cap
  (`hold_release_pm` = 900), so a grasp that keeps squeezing at the hold cap stays clamped;
  the clamp lifts only when `over` is back to 0, i.e. after as much time eased as was spent
  above.

The firmware never sends more than the cap; the load reading only decides when the 2 s are
used. Without feedback (a missed servo) the budget recovers.

**Thermal derating (rule D3).** The feedback block includes the present temperature (register
63, both series). Cap multiplier per servo (`thermal::derate_pm`, integer degrees):

| Present temperature | Cap multiplier | Flexor tendon cap |
|---|---|---|
| up to 55 C (or not read yet) | 100 % | 110 N |
| 55 to 60 C | linear 100 % to 50 % (10 % per degree) | 110 N to 55 N |
| 60 to 65 C | linear 50 % to 25 % (5 % per degree) | 55 N to 27.5 N |
| 65 to 69 C | 25 % | 27.5 N |
| 70 C and above | 0: that servo's torque off (SYNC_WRITE address 40 = 0), FAULT overheat (servo id) | 0 |

Decision, recorded: SPEC 4S says "half cap at 60 C, hold cap at 65 C", but half of the 110 N cap
is the 55 N hold cap, so that curve would be flat from 60 to 65 C; the firmware lead's brief
sets 65 C to half the hold cap (27.5 N, a quarter of the peak cap), which keeps a falling slope
up to the cutoff. The same fractions apply to the SC09 and the wrist servos (their own caps).
The multiplier stacks with the hold clamp (the lower of the two applies first, then the
multiplier; on a flexor clamped to 55 N at 60 C the cap is 27.5 N). 70 C is the STS3215's own
cutout (rule D3), so the firmware turns the servo off there itself and says so. A servo cut by
heat comes back only on an ARM 0 then ARM 1 with its last reading under 65 C; an ARM while it
is still hotter re-enables the others and keeps it off.

**Fans (R3 board).** Both fans on one 25 kHz PWM (GP13), duty from the hottest servo
(`thermal::fan_duty_pct`): 30 % up to 40 C, linear to 100 % at 55 C (so full air before
derating starts), 100 % while no temperature has been read (boot). The board counts each tach
(GP14 fan 1, GP16 fan 2, open collector with the Pico pull-ups, 2 pulses per turn) over 500 ms
windows and feeds rpm = edges x 60 to `Firmware::set_fan_rpm`. A fan reading under 800 rpm
(`fan_stall_rpm`) while the duty is above 50 % for 2 s is stalled: FAULT fan (servo field = fan
number), STATE flag FAN_STALL, THERMAL flag FAN1_STALL or FAN2_STALL; it clears as soon as the
fan reads at or above 800 rpm or the duty drops to 50 % or less. Nothing else changes on a
stall: the derating still protects the servos, and the host decides whether to stop.

Reply timeout of a transaction: wire time of the expected reply + 200 us; on the Pico a reply
also ends early when 200 us pass without a byte after the first one. No retries: a servo that
misses 3 consecutive reads (6 ms for a servo read every tick, 10 ms for a palm SC09 read 3
ticks in 5) raises FAULT no-reply and the NO_REPLY flag; the loop keeps running (the host
decides).

`Firmware::init` (power-up): PING each id, READ its present position, WRITE its torque cap
(waiting for each status reply), SYNC_WRITE goals = present positions, broadcast torque on,
mode Hold. Without host frames the watchdog relaxes the hand 0.6 s after the first tick.

## 7. Watchdog and e-stop

- Watchdog: any valid frame (any type) feeds it. Armed and no valid frame for more than 100 ms:
  mode Hold, targets frozen, Catch cancelled, FAULT watchdog, flag WATCHDOG_HOLD. A valid frame
  during the next 0.5 s resumes (flag cleared, mode stays Hold). Otherwise after 0.5 s: torque
  off broadcast, mode Relaxed, flag WATCHDOG_RELAXED. Frames after that do not re-enable torque;
  only ARM 1 does.
- E-stop input: GP6 reads the e-stop's second contact (NC #2, through J25; high = pressed or
  loop broken). The input or an ESTOP frame (or GRASP Estop): torque off broadcast at the next
  tick (at most 2 ms after the frame; the input is sampled every tick, so servos are limp within
  4 ms of a press), repeated three times, mode Estop, latch, FAULT e-stop, STATE at once. While
  latched nothing is written but the torque-off broadcast. CLEAR unlatches (mode Relaxed) only
  when the input is released at the last tick; then ARM 1 is needed. ARM while latched answers
  FAULT e-stop.
- The hardware cut stays mandatory (bring-up.md, electrical.md section 4): the e-stop's first
  contact (NC #1, in series with the rocker in the live wire) opens the AC input of the 6 V
  supply. The supply output then decays in tens of ms, so the firmware torque-off acts first;
  the hardware cut does not depend on the Pico running.

Deviation from robot-protocol.md: its bridge watchdog (200 ms) cuts torque and latches at
once; HandKit holds for 0.5 s first (a hand holding a caught object should not drop it on a
short USB hiccup) and does not latch (ARM 1 recovers, no CLEAR needed).

## 8. Clock offset and Catch

Every JOINTS, GRASP, CATCH and PING frame carries `host_us`. On arrival the firmware computes
`fw_now - host_us` (mod 2^32) and keeps the minimum over the current and the previous 2 s
window: the frame with the least latency wins (assumed ~zero latency), and clock drift is
forgotten after at most 4 s. The host should PING at 10 Hz or more when idle.

`fire_fw = fire_at_host_us + offset` (mod 2^32), unwrapped around the current firmware time
(valid within +-35 min). Recomputed every tick with the latest offset. The ramp starts at
`t_fire = fire_fw` (not at the tick that notices it), so a late tick catches up on the formula.
A fire time already in the past fires at the next tick with the ramp advanced accordingly.

Contact fire: from `catch_contact_window_us` (80 ms, R3 sim pass; was 250 ms) before `fire_fw`, a pending Catch also
fires at once on a sensed contact (`contact_trigger`), tested each tick (step 4) on the FSR
values of the previous tick and the latest servo loads:

- any FSR above `fsr_threshold` (600 counts);
- any STS3215 flexor (finger MCP or PIP, thumb CMC flexion, MCP or IP) with |load| above
  `catch_load_trigger` (250 per mille of full torque);
- a wrist servo with |load| above `catch_wrist_trigger` (950, was 800) per mille of its present
  torque limit (so the trigger follows the soft window and the current limiter), only on a wrist
  axis within `WRIST_SETTLED_RAD` (3 deg) of its goal: a wrist still moving to the catch pose
  loads its own servo near the limit. In the simulator the 250 ms window with the 800 threshold
  fired most catches 200 ms early on the wrist's own motion and gravity load.

A contact fire starts the ramp at that tick (`t_fire` = the tick time, not the scheduled time),
starts the wrist soft window from there, and sets the FIRED_BY_CONTACT flag until the next
CATCH. A contact sensed before the window opens is ignored. The watchdog hold and the e-stop
cancel a pending Catch.

Late refinements: the host keeps refining `fire_at_host_us` until just before the fire. A CATCH
that arrives while the closure of a fired Catch runs or holds (mode Close or Hold with the grip
on) and whose `fire_at_host_us` lies within `CATCH_REFINE_US` (100 ms) of the fired Catch's is
ignored: before 2026-11-26 it reset the mode to Preshape and reopened a hand that a contact had
just closed. Any other CATCH starts a new catch as before (a new throw has a fire time well
past the fired one; to catch again sooner, send GRASP first).

## 9. Rates and sizes

| Item | Value |
|---|---|
| Control tick | 500 Hz (embassy Ticker, 2 ms) |
| Servo goal update | 500 Hz, all 18 |
| Servo feedback | 500 Hz per STS3215 (all 13), 300 Hz per palm SC09 (3 of 5 per tick), 8 bytes with temperature |
| Bus time per tick | fingers 1,760 us, thumb 1,630 us, wrist 560 us (steady, section 6); at most 1,900 us planned on any tick |
| STATE telemetry | 100 Hz default (`telemetry_every` = 5), 10.7 kB/s |
| THERMAL telemetry | 10 Hz (`thermal_every` = 50), 0.6 kB/s |
| Fan tach | rpm every 500 ms; fan PWM 25 kHz on GP13 |
| Host commands | any rate; JOINTS at the policy rate (e.g. 100 to 500 Hz) |
| Watchdog | 100 ms + 0.5 s hold |

## 10. Alignment with robot-protocol.md

Same: frame layout (minus MAC), MAGIC, CRC field, type codes HELLO 0x01, ARM 0x02, 0x03 for
goals, STATE 0x10, ESTOP 0x20, CLEAR 0x21, FAULT 0x30, PING 0x40, the e-stop rule (broadcast
torque off, repeated 3 times), Feetech packet format and instructions of its section 3.

Different: no MAC (section 2); 0x03 carries joint targets in milliradians with a mask instead of
per-servo goals in 0.1 deg (the hand is tendon-coupled, so goals are joint-space and the firmware
maps them); ARM carries only enable (the torque caps live in the firmware config); STATE carries
joint estimates, loads and FSRs, not per-servo current; temperatures go in the separate THERMAL
frame (0x11, 10 Hz); new types THERMAL 0x11, GRASP 0x50, CATCH 0x51, POSES 0x52; the watchdog holds then relaxes (section 7); the CRC coverage (MAGIC to
end of payload) and the CRC-16 variant are fixed here because robot-protocol.md leaves them open.

## 11. Revision R3 decisions (2026-11-26)

1. Abductions: palm SC09 on direct linkages, `servo angle = joint angle` (horn arm assumed
   equal to the yoke arm), no abduction pulley ratio, no abduction coupling on the MCP or PIP
   tendons (equal 3.5 mm idlers on the abduction axis). The PIP-on-MCP cross coupling stays
   (`cross_coupling` = 1.0). Section 4.
2. Tendon caps: 110 N peak for at most 2 s (509 per mille), 55 N hold (255 per mille), on the
   datasheet stall 1.62 N m; time above the hold cap tracked per flexor from its present load,
   recovering at the same rate, clamp to the hold cap once 2 s are spent. Section 6c.
3. Thermal derating from register 63 (feedback read grows from 6 to 8 bytes): 100 % to 55 C,
   50 % at 60 C, 25 % at 65 C, torque off for that servo and FAULT overheat at 70 C. Section 6c.
4. Fans: 25 kHz PWM on GP13, 30 % to 40 C then linear to 100 % at 55 C; tach on GP14 and GP16,
   2 pulses per turn, rpm every 500 ms; stall = under 800 rpm at a duty above 50 % for 2 s,
   FAULT fan 9. GP17 to GP22 stay free. Section 6c.
5. Telemetry: new THERMAL frame 0x11 at 10 Hz (51-byte payload); STATE unchanged in size,
   flags 14 FAN_STALL and 15 THERMAL added. Section 3.
6. Bus map: fingers bus = the 8 finger STS3215 (one SYNC_READ of 8), thumb bus = 3 thumb
   STS3215 + the 5 palm SC09 (SC09 by single READ, 3 per tick round robin), wrist 17 and 18;
   explicit id-to-bus table in fw-core (`bus::OF_SERVO`); a tick whose writes would push a bus
   past 1,900 us skips that bus's reads. Section 6.
7. Current sense 0.1 V/A, cap 16 A, peak 18 A for 1 s, and the GP6 e-stop second contact:
   unchanged. Sections 6b and 7.
8. Catch: same closure ramp; guidance and `max_close_speed` for the 270 deg/s MCP and a 30 to
   40 deg final close. Section 5.
9. Simulator pass (2026-11-26): contact window 80 ms and wrist trigger 950 with the settled
   rule (section 8); a CATCH refining the fire time of a Catch already fired is ignored
   (`CATCH_REFINE_US`, section 8); the PIP (thumb IP) goal cancels the MCP coupling on the
   measured MCP (`coupling_from_measured`, section 4). The wrist bus takes 700 us on a tick that
   writes its two torque limits (560 us steady), section 6.
