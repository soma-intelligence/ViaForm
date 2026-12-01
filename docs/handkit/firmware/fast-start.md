# HandKit fast start: no custom PCB, the firmware on the Mac

Date 2026-11-26. Status: built and unit tested; run end to end against a Python servo emulator
on a pty; not run on real servos or adapters yet. Numbers marked "estimate" come from the
code's timing model (`handkit-host estimate`), not from hardware.

This path drives the 18 servos of the R3 hand (13 STS3215, 5 SC09) from the owner's Mac through
off-the-shelf USB to half-duplex TTL bus adapters, before the carrier board exists. The driver,
`handkit-host` (crate `handkit/sim/host`), runs the same `handkit-fw-core` `Firmware` as the
Pico 2: Feetech codec, tendon mapping and soft limits, torque caps (110 N peak for 2 s, 55 N hold),
thermal derating and cutoff, grasp state machine, catch scheduling, watchdog, e-stop. Only the
`Port` (bus I/O) and the board inputs differ. Everything on the board that is not the bus is
lost or replaced; section 8 lists it.

## 1. Adapter choice

| Adapter | What it is | Verdict |
|---|---|---|
| Waveshare "Bus Servo Adapter (A)" | USB-C to the half-duplex Feetech SC/ST bus, automatic direction switching, servo headers, a power input that passes to the servo headers | Use this. One per bus is the fast layout (3), one for all buses works at a lower rate |
| Feetech FE-URT-1 | Feetech's own USB to SCS/STS bus board, same job | Equivalent alternative |
| Waveshare ESP32 "General Driver for Robots" | ESP32 board for the RoArm / UGV kits, bus servo port on an ESP32 UART, USB-C into the ESP32 through a USB-UART bridge | Not recommended (below) |

What I am sure of: both small adapters handle direction in hardware, run 1 Mbps, and are what
LeRobot SO-100 and the Feetech FD software use with STS3215 servos, so their bus timing is proven
with these servos.

Uncertain, check on arrival:
- The USB-UART chip of the Waveshare adapter (A): CH343 on the units I know of, possibly CH340
  on other batches. Both appear as `/dev/cu.usbmodem*` or `/dev/cu.wchusbserial*` on macOS.
  macOS 11 and later ship a driver for the CH34x family; if `IOSSIOSPEED` refuses 1,000,000 baud,
  install WCH's own macOS driver. The FE-URT-1 uses a CH340 class chip (same remark).
- Whether the adapter echoes its own transmitted bytes. The driver detects it on the first
  reply (`--echo auto`, default) and drops the echo; `scan` and `bench` print what was found.
- Whether the adapter's bus transceiver needs power on its servo power input to work. If it
  stays silent with only USB connected, feed its power input from the 6 V strip with a short
  22 AWG lead (it then carries no servo current, see section 3) and keep its servo header's V+
  pin disconnected from the bus.
- The adapter (A) has a jumper or switch selecting "USB to bus" versus "MCU UART to bus" on some
  revisions: set it to USB.
- The ESP32 General Driver for Robots: its stock firmware speaks JSON commands at 115200 over
  USB, not a transparent byte bridge. A passthrough mode is not documented in what I know of it.
  A passthrough sketch (USB serial to UART at 1 Mbps) could be flashed, but it adds a firmware
  hop with its own buffering, and the board feeds its battery input voltage (7 to 12.6 V) to
  the servo port, above what the 7.4 V STS3215 and the SC09 (7.4 V max) accept. Use it only if
  its servo power path is confirmed separate; otherwise not at all.

## 2. Parts list (Amazon class)

| Qty | Part | Notes |
|---|---|---|
| 3 (min 1) | Waveshare Bus Servo Adapter (A) (or Feetech FE-URT-1) | one per bus; 1 works at about half the rate |
| 3 | USB-C cable, 0.5 m, data | straight into Mac ports; a hub works but see section 7 |
| 1 | 6 V 20 A 120 W enclosed switching supply ("DC 6V 20A 120W switching power supply", screw terminals, output trim pot) | set to 6.0 V under load at the strips; check that DC minus is not tied to the earth terminal (continuity test) |
| 1 | Latching mushroom e-stop, 22 mm, NC contact rated 10 A 250 V AC | **mandatory**, in the supply's AC live wire |
| 1 | Rocker switch 16 A 250 V (KCD4 class), 3-wire mains cord or IEC inlet, small closed ABS box | mains side, in the box with the e-stop; mains wiring checked by someone qualified |
| 1 | Inline ATC/ATO blade fuse holder, 12 AWG leads, with a 20 A blade fuse | on the + lead next to the supply |
| 3 | Inline ATC fuse holders 14/16 AWG with 15 A, 7.5 A, 7.5 A fuses | one per strip feed: fingers, thumb, wrist |
| 2 | Bus bar or distribution block, 4 to 6 screws, 30 A (or WAGO 221-415, 12 AWG) | + bar and - bar; the - bar is the ground star point |
| 1 pair | XT60 connectors | supply disconnect, keyed |
| 1 m each | Silicone wire 12 AWG red/black, 14 AWG red/black, 16 AWG red/black | supply leads, strip feeds |
| 3 m | 22 to 24 AWG stranded wire, two colours | signal and signal ground to the adapters, twisted |
| 1 kit | 2.5 mm pitch 3-pin "5264" (Molex Mini-SPOX class) housings, crimps, and 3-pin male headers, plus a crimper | the servo connector family |
| 3 | Double-sided perfboard, 2.54 mm | one strip per bus (2.54 vs 2.5 mm pitch is fine over 3 pins) |
| 2 | Waveshare 5264 3-pin cable packs (300 mm and 900 mm) | already in the BOM (`servo_cables`); one 900 mm through the wrist |
| 2 | 40 mm 5 V fans, USB-A plug or a USB-A pigtail, plus a USB charger | fans on plain 5 V (section 8) |
| 1 | Bench supply with current limit (already in bring-up.md) | first power-ups |
| opt. 3 | USB isolator, ADuM3160 class (USB full speed, 12 Mbps) | breaks ground loops between the Mac and the servo ground; works only with full-speed adapters |

## 3. Power and wiring

The adapters never carry servo current. The 6 V supply feeds the servo power rails through
three strips (one per bus) directly; each adapter only drives the signal line and shares a
ground reference taken at the star point. The strips copy the carrier board's branch
connectors J10 to J18 (electrical.md section 4), so no 5264 contact carries more than two
STS3215 (2.5 A at the 110 N cap, 3 A contact rating).

```
MAINS live -- rocker -- MUSHROOM E-STOP (NC, latching) -- 6 V 20 A supply AC in
                                                          (earth to the supply's earth terminal)

supply +V -- 12 AWG -- [20 A ATC] -- XT60 -- 12 AWG -- (+) BAR
supply -V -- 12 AWG --------------- XT60 -- 12 AWG -- (-) BAR  = GROUND STAR POINT

(+) BAR -- 14 AWG -- [15 A]  -- FINGERS strip V+     (-) BAR -- 14 AWG -- FINGERS strip GND
(+) BAR -- 16 AWG -- [7.5 A] -- THUMB strip V+       (-) BAR -- 16 AWG -- THUMB strip GND
(+) BAR -- 16 AWG -- [7.5 A] -- WRIST strip V+       (-) BAR -- 16 AWG -- WRIST strip GND

Each strip: three rails on perfboard (V+ and GND in 16 AWG bare wire along the board, SIG thin),
and 3-pin male headers, pin order as on the servo cable (GND, V+, SIG; check against a servo
lead before soldering):

  FINGERS strip: F1 ids 2, 3 | F2 ids 5, 6 | F3 ids 8, 9 | F4 ids 11, 12
                 (one 300 mm cable per header to the first STS3215, the second daisy-chained)
  THUMB strip:   T1 id 13 | T2 ids 15, 16 | PALM: 900 mm cable through the wrist bore
                 -> SC09 pass-through boards -> ids 1, 4, 7, 10, 14
  WRIST strip:   W1 id 17 | W2 id 18

Adapter, per bus (its servo header, 3 pins):
  SIG -- 24 AWG ------------------- strip SIG rail
  GND -- 22 AWG, twisted with SIG -- (-) BAR (star point), NOT the strip GND rail
  V+  -- not connected (pull the crimp out of the housing)
  USB -- Mac

Fans: USB charger 5 V -> 2 x 40 mm fans aimed at the servo bay (no wire to the servo ground)
```

Why the adapter ground goes to the star point: with two or three adapters on one Mac, their
grounds join through USB. If each adapter took its ground from its own strip, the servo return
current would see a parallel path strip A, adapter A, Mac, adapter B, strip B, and push part of
the return current through USB cable grounds. All adapter grounds at the one star point see no
voltage between them, so no current flows there. The strip ground sits at most 0.04 V above
the star (10 A on 0.5 m of 14 AWG at 8.3 mOhm/m), negligible for the bus logic levels. An
ADuM3160 isolator per adapter removes the question entirely.

Current per strip at the caps (electrical.md section 3): fingers 8 x 1.25 A = 10 A, thumb
3 x 1.25 A + 5 x 0.15 A = 4.5 A, wrist 2 x 1.1 A = 2.2 A (4.4 A stalled). Feeds: 14 AWG
fingers, 16 AWG thumb and wrist; strip fuses 15 A, 7.5 A, 7.5 A protect the feeds and the
perfboard. The 20 A main fuse holds the 16 A firmware cap and its 18 A 1 s peak indefinitely (a
blade fuse holds 110 % of its rating) and clears a short against the supply's own limit (about
22 to 24 A). Since the 16 A cap now acts on an estimate (section 8), the fuse and the supply's
limit are the only hard bounds: keep `--cap-pm 250` until bring-up section 7 passes.

The 900 mm palm lead: the 5 SC09 draw about 0.75 A in use and 5 A only all stalled in a fault
(the SC09 cap is 814 per mille of 1.0 A stall each). The stock Waveshare lead is fine for that.
Run it through the 22 mm wrist bore with the sheaths, keep it off the tendon paths, and keep its
signal and ground wires together (the stock cable does). It is the longest bus (about 1.5 m with
the strip): if `bench` shows timeouts only on the palm ids, check that lead first.

Bus loading on one shared adapter: 18 servos on one signal line is more than the carrier
board ever drives (8 per bus, electrical.md section 5, which estimated 12 servos as still
inside the low-level margin with a 150 Ohm driver). The adapter's driver strength is not
documented. If a single adapter shows timeouts with all three strips joined, split the buses
over two or three adapters.

Sharing an adapter: join the SIG rails of the strips it serves with 24 AWG from its header
(a short star from the adapter, not a chain), and its ground goes to the star point as above.

## 4. Build

No downloads: the crate depends only on `handkit-fw-core` (path) and `libc`, already in the
local cargo registry. The serial port is opened with `std::fs::OpenOptions` and configured with
termios; 1,000,000 baud is set with the macOS `IOSSIOSPEED` ioctl (no `stty` fallback needed),
and the driver's receive latency is lowered with `IOSSDATALAT` (1 us by default).

```
cd handkit/sim/host
CARGO_TARGET_DIR=../../../target/hk-host cargo build --offline --release
CARGO_TARGET_DIR=../../../target/hk-host cargo test --offline
alias hk=../../../target/hk-host/release/handkit-host
hk --help
```

Adapter paths: `ls /dev/cu.*` before and after plugging each adapter in. Always the `cu.` node.
Label each adapter with its bus.

## 5. Servo ids

Every new SC09 and STS3215 ships as id 1, 1 Mbps. Ids and series per bus are the R3 table of
bring-up.md section 3 (fingers 2 3 5 6 8 9 11 12 STS3215; thumb 13 15 16 STS3215 and 1 4 7 10
14 SC09; wrist 17 18 STS3215). One servo at a time, powered from its strip (bench supply, 1 A
limit for an SC09, 2.5 A for an STS3215), nothing else on the strip:

```
hk --port /dev/cu.ADAPTER scan            # the new servo answers as id 1
hk --port /dev/cu.ADAPTER set-id 1 5      # series read from the model register;
                                          # --series sts|scs if the model is unknown
```

`set-id` unlocks the EEPROM (lock address 55 on STS, 48 on SCS), writes id (address 5), locks
again on the new id and pings it. It refuses when the old id answers on two adapters or when
the new id is taken, and warns when the servo's series does not match the id (the id fixes the
series in fw-core). `scan` flags a wrong series, a wrong bus and a baud register other than 0.

## 6. Commands, in order

Global options go before the command. Bus mapping: `--fingers`, `--thumb`, `--wrist` with a path
each, or `--port PATH` for all three; a path given for several buses means they share that
adapter and their transactions run in turn.

```
M="--fingers /dev/cu.F --thumb /dev/cu.T --wrist /dev/cu.W"

hk estimate                         # no hardware: rate per adapter layout
hk $M scan                          # every id, model, firmware, position, voltage, temperature
hk $M bench                         # USB round trip per adapter, full tick time, picked rate
hk $M center                        # counts vs centre, spool and joint angles; torque untouched
                                    # -> write calib.txt: lines 'id dir offset_counts'
hk $M --calib calib.txt center      # every joint reads 0 within 1 deg in the straight pose
hk $M --calib calib.txt monitor     # temperatures, loads, derate, voltage, current estimate
hk $M --calib calib.txt --cap-pm 250 hold        # arms at the present pose; test SPACE, c, q,
                                                 # Ctrl-C and the mushroom here (section 7)
hk $M --calib calib.txt --cap-pm 250 open
hk $M --calib calib.txt --cap-pm 250 preshape
hk $M --calib calib.txt --cap-pm 250 close 0.3 0.5   # preshape 0.4 s, then close
hk $M --calib calib.txt --cap-pm 250 release
hk $M --calib calib.txt close                    # full caps once bring-up section 7 passed
hk $M --calib calib.txt catch --in-ms 800        # fires 800 ms from now (or on a load contact)
hk $M --calib calib.txt serve                    # host protocol on tcp://127.0.0.1:7878
hk $M relax                                      # torque off, exit
hk $M estop                                      # torque off x3 on every adapter, exit
```

Keys while a command runs: SPACE = software e-stop (latched, torque off broadcast three times on
every bus), `c` = clear and re-arm, `r` = release, `q` = release, relax and quit. Ctrl-C =
e-stop and exit. `--for-ms N` runs N ms then releases, relaxes and exits, for scripts.

Poses and catch: `preshape`, `close` and `catch` send the POSES of
`docs/handkit/sim/train/policy.json` (the simulator's `hand_poses`: preshape fraction, thumb
abduction, wrist flexion), and `catch` uses its `close_speed`, `strength`, `wrist_soft` and
`soft_time_s` (the current file lacks the last two: the scripted 0.3 and 150 ms are used and
printed). Without the file, or with `--default-poses`, fw-core's default poses, the fastest
speed the MCPs follow, full strength and no wrist softening. The driver prints a note when a
speed is above `max_close_speed` (the current policy asks 0.93 where the MCPs follow 0.50).

`serve` exposes the exact host protocol of the Pico (protocol.md) over a local TCP socket: one
client, frames in and out unchanged, so host tools and the simulator side need only a socket in
place of the USB CDC port. TCP was chosen over a pty because it needs nothing but `std`; a tool
that insists on a tty can use `socat pty,link=/tmp/handkit,raw,echo=0 tcp:127.0.0.1:7878` if
socat is installed. As on the Pico, the hand is armed at start and the watchdog relaxes it 0.6 s
later unless a client sends frames; the client sends ARM 1 to take over.

Other options: `--hz N` forces the tick rate (default `auto`), `--usb-timeout-ms` sets the USB
round trip allowance per read (default 4 ms; 20 for an FTDI adapter left at its 16 ms latency
timer), `--thumb-reads N` sets how many SC09 READs run per tick (1 to 5, default 3), `--echo`,
`--latency-us`, `--no-current-estimate`, `--listen`.

## 7. Rates

Per tick, fw-core writes goals with one SYNC_WRITE per bus and reads feedback: one SYNC_READ of
the bus's STS3215 plus `read_group` single READs of its SC09 (fingers 1 read, thumb 1 + 3,
wrist 1). Over USB a write costs only its wire time (the driver queues it and moves on), but
every read is a USB round trip: request out, wait, reply back. Buses on different adapters run
in parallel; buses on one adapter run in turn. The thumb bus, with four reads, sets the pace.
The driver measures 120 ticks at start (`--hz auto`), takes the 95th percentile plus 15 % and
rounds up to 500, 400, 300, 250, 200, 150, 125, 100, 80, 60, 50, 40, 30, 20 or 10 Hz.

USB round trip (RT): a full-speed adapter answers in about 1 ms at best (1 ms USB frames), 2 ms
typical; an FTDI chip holds short replies for its latency timer (16 ms default, 1 ms when
lowered, which macOS's built-in FTDI driver may not expose). The CH34x latency on macOS has not
been measured here.

Estimate (`hk estimate`, default `--thumb-reads 3`; STS3215 feedback at the tick rate, SC09 at
3/5 of it):

| Layout | RT 1 ms | RT 2 ms | RT 4 ms | RT 16 ms |
|---|---|---|---|---|
| 3 adapters (fingers, thumb, wrist) | 150 Hz (need 5.8 ms) | 100 Hz (9.8 ms) | 50 Hz | 10 Hz |
| 2 adapters (fingers + wrist, thumb) | 150 Hz (5.8 ms) | 100 Hz (9.8 ms) | 50 Hz | 10 Hz |
| 2 adapters (fingers, thumb + wrist) | 125 Hz (7.3 ms) | 80 Hz (12.3 ms) | 40 Hz | 10 Hz |
| 1 adapter (all three buses) | 80 Hz (10.1 ms) | 60 Hz (16.1 ms) | 30 Hz | unusable (100 ms) |

With `--thumb-reads 1` (SC09 feedback slows, the abductions barely move in a grasp):

| Layout | RT 1 ms | RT 2 ms |
|---|---|---|
| 3 adapters | 300 Hz (3.3 ms) | 150 Hz (5.3 ms) |
| 2 adapters (fingers + wrist, thumb) | 200 Hz (4.5 ms) | 150 Hz (6.5 ms) |
| 2 adapters (fingers, thumb + wrist) | 200 Hz (4.9 ms) | 125 Hz (7.9 ms) |
| 1 adapter | 125 Hz (7.6 ms) | 80 Hz (11.6 ms) |

So 500 Hz is out of reach over USB adapters (it needs a round trip under about 0.3 ms); the best
case is 150 to 300 Hz with three adapters. If two adapters are bought, put the thumb bus alone.
For the catch, the tick rate sets the closure's time resolution (the firmware ramps over
0.1 s / speed, 200 ms at the default speed) and the catch fire jitter (one tick); 100 Hz gives
10 ms of fire jitter against the Pico's 2 ms.

Measured at bring-up (fill in from `hk bench` and the status line of a running command):

| Layout | Adapter, chip | PING RT median / p95 (us) | Tick p95 (us) | Picked rate | Timeouts per 1000 reads |
|---|---|---|---|---|---|
| 3 adapters | | | | | |
| 2 adapters (fingers + wrist, thumb) | | | | | |
| 1 adapter | | | | | |
| 3 adapters through a hub | | | | | |

USB hubs: full-speed adapters behind a USB 2.0 hub use its transaction translator; a single-TT
hub shares one among all ports and may add delay. Prefer direct Mac ports or measure both.

## 8. What is lost versus the Pico board

| Board feature | Fast start | Consequence |
|---|---|---|
| FSR fingertip pads (ADC through the 4051 mux) | none: `Inputs.fsr_raw` is zero | catch contact trigger falls back to servo load only (flexor load above 250 per mille, wrist load above 800 per mille of its limit); STATE.fsr reads 0, the CONTACT flag never sets |
| Total-current shunt (ADC2) and the 16 A / 18 A limiter on it | estimate: sum over servos of 20 mA + present load x stall current (STS3215 2.2 A, SC09 1.0 A at 6 V) fed to the same fw-core limiter | the limiter acts on an estimate: it reads high while servos move fast (back EMF) and cannot see a shorted cable or a servo that stopped answering. The 20 A fuse and the supply's limit are the hard bounds. `--no-current-estimate` turns it off |
| Supply voltage sense (ADC1) | the servos' own present voltage (register 62) from the feedback replies, lowest one | SUPPLY_LOW still works, 0.1 V resolution, only from servos that answer |
| Hardware e-stop input (GP6, NC #2, torque off in 4 ms) | none. The mushroom on the supply's AC side is **mandatory** and is the only path that works when the Mac or the driver hangs | stopping takes the supply's output decay (tens of ms under load) instead of 4 ms |
| Fans PWM (GP13) and tach (GP14, GP16) | fans on plain 5 V from a USB charger, always full speed | no fan stall detection (fw-core never gets rpm, so never judges a stall); THERMAL.fan_rpm reads 0. Check by eye that both fans spin |
| Deterministic 2 ms tick on core 1 | Mac thread with sleep and spin, USB in the loop | 150 Hz at best, macOS scheduling jitter (the status line prints loop min, median, p95, max and the overrun count); a late tick delays goals and feedback, the firmware's time based ramps and budgets stay correct |
| Watchdog when the host dies | the firmware watchdog still relaxes the hand 0.6 s after the last host frame in `serve` | the firmware and the host now run in the same process: if `handkit-host` is killed (`kill -9`), crashes hard or the Mac sleeps, the servos keep torque on at their last goal (Feetech servos have no communication timeout). A panic writes the torque-off broadcast before exiting, Ctrl-C and SIGTERM do the e-stop, but the mushroom is the only cover for the rest |
| Logic power from the 5 V buck | the adapters live on USB power | unplugging an adapter stops its bus mid-grasp: its servos hold their last goal at torque. Treat an unplug like a hang: mushroom |

Safety rules of bring-up.md section 0 all apply, plus: test the mushroom while holding
(`hold`), and test `kill -9` of the driver while holding at `--cap-pm 250` so the owner has seen
that the hand stays stiff and the mushroom is the way out.

## 9. Moving to the Pico board later

- Same firmware: `handkit-fw-core` is unchanged; on the board it ticks at 500 Hz with every bus
  local and the FSRs, current sense, e-stop input and fans back.
- Same servos, ids, cables and harness: the strips' headers map one to one to J10..J13 (F1..F4),
  J14 (T1), J15 (T2), J18 (palm lead), J16, J17 (W1, W2). The supply, 20 A fuse, XT60, rocker and
  mushroom stay; the mushroom's second NC contact (NC #2) goes to J25. Fans move to J26, J27.
- Calibration: the `--calib` file's `dir` and `offset_counts` go into fw-core `Config`
  (bring-up.md section 4), since the Pico has no calibration file yet.
- Poses: the host sends POSES from the policy, as `handkit-host` does.
- Host tools that talked to `serve` switch from the TCP socket to the Pico's USB CDC port
  (`/dev/cu.usbmodem*`): same frames.
- Keep one adapter as a service tool: `scan` and `set-id` on a single servo outside the hand.

## 10. Code map and gaps

`handkit/sim/host/src`: `serial.rs` (tty, termios, IOSSIOSPEED, IOSSDATALAT, emergency torque
off), `adapter.rs` (one adapter shared by its buses, the fw-core `Port` of each bus, echo
handling, USB timeouts; tests with a fake adapter around `fw-core::emu`), `hand.rs` (the
firmware and its inputs), `rate.rs` (rate model, period choice, current estimate), `policy.rs`
(policy.json without a JSON crate), `keys.rs` (single keys, signals), `main.rs` (CLI).

What fw-core does not have that this path would use (written around in the host crate):
- Reply timeouts are sized for a local UART (wire time + 200 us). The host `Port` adds its own
  USB allowance; a `Config` field for the reply margin would be cleaner.
- No way to merge the SYNC_READs of buses that share one wire: on one adapter the three
  SYNC_READs could be one (13 STS3215), saving two round trips per tick.
- The feedback block (addresses 56 to 63) stops before present current (69): a real per-servo
  current would need an extra read; the host estimates from load instead.
- Present voltage (62) is read but not exposed; the host sniffs it from the replies.
- No accessor for which servos have feedback after start: the host uses temperature != 0.
- `BUS_BUDGET_US` checks wire time only; over USB it never drops reads, which is right at the
  lower tick rates but means the budget does not model the round trip.
- Calibration lives in `Config::default()` source; there is no file format (the host's `--calib`
  is local to it).
