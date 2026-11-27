# HandKit firmware

Firmware for the HandKit controller (Raspberry Pi Pico 2, RP2350A) driving (SPEC revision R3) 13 Feetech
STS3215 servos in the forearm (the 11 finger and thumb flexion axes and the 2 wrist axes) and 5
SC09 (SCS0009 class) in the palm on direct linkages (the 4 finger abductions and the thumb CMC
abduction) on three half-duplex 1 Mbps buses (fingers on UART0: the 8 finger STS3215; thumb on
UART1: the 3 thumb STS3215 and the 5 palm SC09; wrist on a PIO UART; run side by side every 2 ms
tick), 5 fingertip FSRs, an e-stop input, a supply current limiter (16 A continuous, 18 A for
1 s, from the shunt amplifier on ADC2), tendon force caps (110 N peak for at most 2 s, 55 N
hold), thermal derating from each servo's temperature, two fans (PWM and tach), and a USB link
to the host.
Produced 2026-11-26 by the simulation + firmware workstream; revision R3 the same day.

## What was produced

| Path | What |
|---|---|
| `handkit/fw-core` | `handkit-fw-core`, workspace member, `no_std`, no alloc, no dependencies. Feetech codec (`feetech`), joint/spool/count mapping and soft limits (`mapping`), host frames (`host`), derating, fan curve and fan stall (`thermal`), the control loop (`Firmware`), and with feature `std` a servo bus emulator (`emu`) for tests and the SIL harness |
| `handkit/fw-pico` | `handkit-fw-pico`, Pico 2 binary on embassy-rp 0.10 (not a workspace member, own `Cargo.lock`) |
| `handkit/fw-pico/src/board.rs` | pin map of the R3 board (electrical.md section 2) |
| `handkit/fw-pico/tools/elf2uf2.py` | ELF to UF2 converter for the RP2350 (python3, standard library) |
| `docs/handkit/firmware/handkit-fw-pico.uf2` | flashable image |
| `docs/handkit/firmware/protocol.md` | host protocol, tick order, bus budget, state machine, watchdog, e-stop, clock offset, closure ramp formula |
| `docs/handkit/firmware/bring-up.md` | flashing, ids, calibration, tensioning, first motions, safety |

## Build, test, flash

```sh
cd Soma_Tools/ViaForm
export CARGO_TARGET_DIR=$PWD/target/hk-sim
cargo test -p handkit-fw-core --features std           # 43 tests
cargo build -p handkit-fw-core --target thumbv8m.main-none-eabihf   # no_std check

cd handkit/fw-pico
CARGO_TARGET_DIR=../../target/hk-pico cargo build --release
python3 tools/elf2uf2.py ../../target/hk-pico/thumbv8m.main-none-eabihf/release/handkit-fw-pico \
  ../../docs/handkit/firmware/handkit-fw-pico.uf2
```

`cargo run --release` inside `handkit/fw-pico` runs the converter as the cargo runner (writes
`<elf>.uf2` next to the ELF). Flash: hold BOOTSEL, plug USB, drag the UF2 onto the `RP2350`
drive (bring-up.md section 1).

Toolchain: rustc 1.99, edition 2024, target `thumbv8m.main-none-eabihf`. Crates:
embassy-rp 0.10.0 (`rp235xa`, `time-driver`, `critical-section-impl`, `unstable-pac`,
`executor-thread`), embassy-executor 0.10.0 (no platform feature: the multicore thread
executor comes from embassy-rp), embassy-time 0.5.1, embassy-usb 0.6.0, embassy-sync 0.8.0,
embassy-futures 0.1.2, cortex-m 0.7, cortex-m-rt 0.7, panic-halt 1.0, static_cell 2.1.
No defmt (linker args `--nmagic -Tlink.x` only). The IMAGE_DEF block is emitted by embassy-rp
0.10 itself (default `secure_exe`, `.start_block` at 0x10000114, inside the first 4 KB); the
firmware does not declare its own, which would duplicate it.

## Verified numbers

Updated 2026-11-26 for SPEC revision R3:

- Tests: `cargo test -p handkit-fw-core --features std`: 44 passed (24 unit: codec 9,
  mapping 6, host 6, thermal 3; 20 firmware integration tests against the three-bus emulator
  `EmuHand`). Covered: the manual's ping `FF FF 01 02 01 FB`, READ, WRITE goal position in both
  byte orders, SYNC_WRITE, SYNC_READ, status decode, checksum, header and length errors, every
  partial buffer, noise skipping, sign-magnitude; joint/spool exact round trip,
  joint/spool/count round trip within quantisation, cross coupling, direct abductions with no
  coupling (10 deg = 34 SC09 counts), clamping; host frame round trip of all 12 types (THERMAL
  included, 61-byte frame), resync after a corrupted byte, oversize LEN, CRC check value; the
  derating curve (55, 56, 58, 60, 62, 65, 69, 70 C), the fan curve, fan stall after 2 s; the R3
  bytes of one tick on each bus (fingers: 8-servo goals SYNC_WRITE and one SYNC_READ of 8 x 8
  bytes; thumb: goals to 1, 4, 7, 10, 13 to 16, SYNC_READ of 13, 15, 16, 3 SC09 READs; wrist),
  bus time per bus equal to the board lead's 1,760 / 1,630 / 560 us, the SC09 round robin (each
  read 3 ticks in 5), feedback to joint estimate and temperature, Grasp Close ramp, Catch fired
  at the right firmware time with a 3 s clock offset and 3 ms latency, the fire tick skipping
  reads on the fingers and thumb buses to stay under 1,900 us, Hold, Release, JOINTS mask and
  clamp, watchdog hold at 100 ms and relax 0.5 s later, no auto re-arm, e-stop latch from input
  and frame, CLEAR and ARM rules, contacts, load spike, missing servo fault, HELLO and PING
  replies, telemetry rate, clock offset minimum, current sense scale, current limiter, Catch
  fired early by a contact and by a flexor load, a late CATCH refinement ignored after a contact
  fire, wrist soft window, PIP goal taking up the measured MCP lag; tendon peak budget (clamp to
  255 after 2 s at 86 N, kept while squeezing at the hold cap, released 2 s after easing),
  thermal derating of a flexor and an SC09 with the register values written, the 70 C cut of one
  servo (only that servo limp, FAULT overheat once, kept off by an ARM while still at 66 C, back
  after cooling), fan duty from the hottest servo, FAN fault on fan 2 at 0 rpm, THERMAL frames
  at 10 Hz, catch speed guidance.
- The simulator crate (`handkit-sim`, not edited here) still compiles against the new fw-core
  (`cargo check -p handkit-sim --all-targets`); its own tests were not run by this workstream.
- `handkit-fw-core` builds `no_std` for `thumbv8m.main-none-eabihf`.
- `handkit-fw-pico` release build: no warnings from our code. Flash image 57,240 bytes after
  the 2026-11-26 simulator pass (two segments: 46,440 bytes from 0x10000128 with the vector
  table, start block and `.text`, and 10,504 bytes of `.rodata`); the R3 split before it was
  56,812 bytes (`.text` 46,044, `.rodata` 10,472), RAM `.bss` 31,304 bytes (includes the 16 KB
  core 1 stack). About 1.4 % of the 4 MB flash and 6 % of the 520 KB SRAM.
- UF2: 225 blocks of 512 bytes: 224 payload pages of 256 bytes at
  0x10000000.., family 0xE48BFF59 (RP2350 ARM Secure), plus the RP2350-E10 absolute block first
  (see below).
- Bus budget per 2 ms tick at 1 Mbps (emulator measurement, return delay assumed 20 us per
  reply), the three buses in parallel, 8-byte feedback reads: fingers 1,760 us (goals 32 bytes,
  SYNC_READ of the 8 STS3215), thumb 1,630 us (goals 32 bytes, SYNC_READ of 3, 3 SC09 READs),
  wrist 560 us (700 us on a tick that also writes the two wrist torque limits: the 140 us limit
  SYNC_WRITE at a Catch soft window start or end, a derate or a current limiter step; the
  wrist bus keeps its reads since 700 us is far under 1,900). A tick whose torque-limit writes would take a bus past 1,900 us skips that bus's
  reads (fingers with all 8 limits: 640 us; thumb with both series: 720 us). Each servo: goal
  at 500 Hz, feedback at 500 Hz (STS3215) or 300 Hz (palm SC09). Computation in protocol.md
  section 6.
- `elf2uf2-rs` 2.2.0 (installed in `~/.cargo/bin`) only knows the RP2040 family id 0xE48BFF56
  (source `src/uf2.rs`), so its UF2 would be rejected by the RP2350 boot ROM; hence the python
  converter. picotool is not installed; `brew install picotool` is the alternative and also
  adds the E10 block.

## Feetech protocol sources

| Source | Confirmed |
|---|---|
| FTServo SDK, github.com/ftservo/FTServo_Arduino `src/INST.h` | instruction codes PING 0x01, READ 0x02, WRITE 0x03, REG_WRITE 0x04, ACTION 0x05, SYNC_READ 0x82, SYNC_WRITE 0x83 |
| same, `src/SCS.cpp` | header `FF FF`, checksum `~(ID + LEN + INSTR + params)`, SYNC_WRITE `LEN = (n + 1) * count + 4` to 0xFE, SYNC_READ `FF FF FE (count + 4) 82 addr len ids chk` with one status packet per id, `Host2SCS`: `End = 1` writes the high byte first |
| same, `src/SCSCL.h` / `SCSCL.cpp` | SCS map: ID 5, baud 6, angle limits 9 and 11, torque enable 40, goal position 42, goal time 44, goal speed 46, lock 48, present position 56, speed 58, load 60, voltage 62, temperature 63, moving 66, current 69; `End = 1` (big-endian); speed sign bit 15, load sign bit 10 |
| same, `src/SMS_STS.h` / `SMS_STS.cpp` | STS map: same addresses for 5..47 and 56..69, offset 31, mode 33, acceleration 41, torque limit 48 (2 bytes), lock 55; `End = 0` (little-endian); position and speed sign bit 15, load sign bit 10 |
| Waveshare SC servo memory table, docs.waveshare.com/Memory_Map_Explanation/SC_Servo_Memory_Map_Explanation | END byte (address 2) = 1, big-endian; max torque 16 (EEPROM, 0..1000 = 0.1 %); 48 is the lock flag; NO torque-limit register in RAM; load BIT10 direction; 1024 steps |
| Waveshare ST servo memory table, docs.waveshare.com/Memory_Map_Explanation/ST_Servo_Memory_Map_Explanation | END = 0, little-endian; max torque 16 copied to torque limit 48 at power-on; lock 55; position, speed BIT15, load BIT10; 0.087 deg per step (4096 per turn) |
| Feetech SCSCL analysis, wiki.aifitlab.com/feetech-servo-motor-docs/feetech-scscl-servo-memory-table-analysis | confirms the SC table (16 max torque, 48 lock flag, 60 load BIT10, no RAM torque limit) |
| picotool `elf2uf2/elf2uf2.cpp` (pigweed.googlesource.com mirror of raspberrypi/picotool) | RP2350-E10 workaround: an absolute-family block (0xE48BFF57, `num_blocks` 2, payload 0xEF, flag extension + `RP2_IGNORE_BLOCK`) before the flash image, targeting the end of flash |

The ping example `FF FF 01 02 01 FB` is the Feetech manual's (as quoted in the task brief); the
test also checks it against the checksum formula.

## Decisions

- Torque cap on the SC09: the SCS map has no RAM torque limit (48 is the lock flag), so the
  firmware writes the EEPROM "max torque" register (16) with the lock flag left at 1, which the
  memory table says is not persisted. The STS uses its RAM torque limit (48). Caps: STS3215
  flexors 509 of 1000 peak (110 N x 7.5 mm spool = 0.825 N m of the datasheet 1.62 N m stall at
  6 V) and 255 hold (55 N), SC09 abductions 814 (R3: no tendon, a gear and ball-link
  protection), wrist 600.
- R3 decisions (abduction mapping, peak and hold caps, derating curve, fans, THERMAL frame, bus
  map): protocol.md section 11.
- Feedback read is 8 bytes from 56 (position, speed, load, voltage, temperature): position and
  load are not adjacent on either series, and R3 needs the temperature every read.
- Thermal derating writes the SC09's register 16 at most once per degree of temperature change
  (integer degrees), so the EEPROM-backed register is not rewritten every tick.
- Telemetry at 100 Hz by default (`telemetry_every = 5`), 500 Hz possible (53.5 kB/s).
- Watchdog holds 0.5 s before relaxing and needs ARM (not CLEAR) to recover.
- No HMAC on the USB link (protocol.md section 2).
- Core 0 runs USB, core 1 runs the 500 Hz loop. The bus I/O on core 1 never blocks on one bus:
  each bus is a `Port` (start, then poll) over its UART or PIO FIFOs, and the loop polls the
  three in turn until all are done, so they transfer at the same time. USB traffic never
  delays a tick.
- Feedback reads use one READ per SC09 (SYNC_READ is not confirmed on the SCS0009) and one
  SYNC_READ for the STS3215 ids of each read group (`Config::sync_read_sts`).
- Supply current cap 16 A continuous, 18 A for up to 1 s (`Config::current_cap_ma`,
  `current_peak_ma`, `current_peak_us`), on the 6 V 20 A supply; current sense 0.1 V/A
  (`Config::isense_mv_per_a` = 100). The cap
  scales every torque limit by allowed / measured, never below 25 %. Host packets are timestamped on arrival (core 0) for the clock offset.
- A tick whose torque-limit writes would take a bus past 1,900 us skips that bus's reads.
- Fan tach edges are counted on core 0 (GPIO interrupts, embassy `wait_for_falling_edge`),
  because core 0 owns IO_IRQ_BANK0 and is idle apart from USB; core 1 reads the counters every
  250 ticks. GP14 and GP16 are PWM channel A inputs, which cannot count edges (only channel B
  pins can), so the PWM counter mode was not an option; PIO1 stays free.
- E-stop input polarity follows `docs/handkit/pcb/board.json` J25 ("NC contact to GND"): with
  the pull-up, high = pressed or broken loop (fail safe), not the "active low" of the brief.
- Pin map in `board.rs` follows docs/handkit/pcb/electrical.md section 2 (three buses, R3
  fans on GP13, GP14, GP16; GP17 to GP22 free).
- USB id 1209:0001 (pid.codes test PID) until a PID is requested.
- Defaults for `fsr_threshold` (600 counts) and `load_spike` (90 %) are placeholders until
  measured.

## Not verified

- Nothing ran on real hardware: no Pico 2 was flashed, no servo was driven, the UF2 was not
  dragged onto a board. The register addresses come from the SDK and the memory tables, not
  from reading a real SC09 or ST3215.
- Whether writing SCS register 16 at run time changes the torque limit immediately (GAPS.md).
- Servo return delay (20 us assumed in the budget) and the real bus turnaround time.
- The three-bus code on the Pico: the PL011 register-level port, the PIO UART port (end of
  transmission taken from the TX state machine's stall flag) and the parallel polling were
  only compiled, never run; the SIL runs the same fw-core code against the emulator only.
- The current amplifier offset, gain and noise; the limiter's behaviour with real servo
  current (it assumes current follows the torque limit).
- That the STS3215 present load is per mille of the same full scale as its torque limit (the
  2 s peak budget compares the two), that it reads at or under the limit while clamped, and
  the load noise near the hold cap.
- The temperature register on a real SC09 and STS3215 (address 63, 1 byte, C), how fast it
  follows the motor winding, and the fan PWM (GP13 driven push-pull at 3.3 V), tach counting
  and the 800 rpm stall floor with a real 5 V fan.
- The abduction linkage ratio (horn arm = yoke arm assumed).
- The E10 absolute block was built from picotool's source description, not compared byte for
  byte with a picotool-made UF2.
- USB CDC throughput and latency on macOS, the ADC readings of the FSR dividers, the supply
  divider ratio.

## Software in the loop

The simulator drives `handkit-fw-core` (feature `std`) through the same `Firmware` API with
emulated servos. Its harness, numbers and results are in `docs/handkit/sim/README.md`.
