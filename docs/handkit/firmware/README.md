# HandKit firmware

## R5 (current hardware): muscle-unit drivers and hub

SPEC revision R5 replaces the R3 servos with 12 muscle units (2207 BLDC, 6:1 cycloid, spool,
MT6701 encoder) and one HK-MD FOC driver per unit, all in the elbow cap with the HK-HUB.
There were 11 units until the owner added TAB (thumb abduction, the second motorised thumb
axis) on 2026-11-27: address 12, finger-unit parameters (`r5::TAB`).
Written 2026-11-27 by the electronics workstream, revised the same day after two independent
reviews (`docs/handkit/review/electronics.md`, `electronics-2.md`). The R3 sections further down still describe the
R3 modules of fw-core (kept, their tests still run) and are superseded for hardware.

### What was produced (R5)

| Path | What |
|---|---|
| `handkit/fw-core/src/r5/` | pure `no_std` R5 logic, host-testable: `math`, `foc` (current loop, SVPWM, angle advance), `encoder` (MT6701 frame, CRC-6, PLL tracker with slew and stale checks), `limits` (thermal, I2t, force cap with hold rule), `muscle` (Move / Impedance / Force, momentum observer = series-elastic force estimate, impact handling, tendon-stretch compensation), `driver` (one HK-MD: states, faults, regeneration limit, under-voltage foldback and ride-through, encoder safe state), `bus` (RS-485 frames and the streaming receiver `Rx`), `catch` (Track, Preshape, Anticipate, Hold, Open, compliant give), `hub` (e-stop, host timeout, supply budget), `link` (host protocol v5), `ident` (rotor inertia from spin-up and coast-down), `plant` (motor + tendon + finger model and the 12 V bus with supply path, bank and chopper, for tests and the simulator) |
| `handkit/fw-core/tests/r5_loop.rs` | closed loop: the driver code against the plant at 20 kHz through the real sample path |
| `handkit/fw-core/src/r5/slot.rs`, `tests/bus_timing.rs` | driver-side reply timing (RX timeout timestamp to TIMER1 alarm, late alarms dropped, cycle cost estimates) and its timing model: twelve drivers and the hub on one bus, each a preemptive priority scheduler (P0 alarms, P1 UART, thread tick) |
| `handkit/fw-pico/src/bin/hk_md.rs` | RP2354A driver binary (HK-MD-L): PWM slices 2 to 4, ADC 26 to 29, bit-banged SSI at about 1.5 MHz (encoder over at most 0.3 m of ribbon), UART0 RS-485 through `bus::Rx` in the UART interrupt (level + RX timeout), reply started by a TIMER1 alarm (12 MHz) and DE (GPIO12, moved from GPIO8 for the HK-MD-L routing) released by a second alarm, no blocking send; control tick on the latched wrap of PWM slice 5 (in step with the motor slices, wraps at their top); vector table and bus handlers in SRAM; address from `HK_MD_ADDR` at build time (1 to 12, any other value fails to compile) |
| `handkit/fw-pico/src/bin/hk_hub.rs` | Pico 2 hub in the elbow cap: USB CDC (VID 0x1209 PID 0x0005), 1 ms cycle, RS-485 master, RUN, e-stop input, VM relay |
| `docs/handkit/firmware/hk_md.uf2`, `hk_hub.uf2` | images built from those binaries (hk_md with the default address 1) |
| `docs/handkit/firmware/protocol-r5.md` | host link v5 and the driver bus |

### Build, test, flash (R5)

```sh
cd Soma_Tools/ViaForm
cargo test -j 4 -p handkit-fw-core                         # lib only (54 tests)
cargo test -j 4 -p handkit-fw-core --features std --release # lib + tests/firmware.rs + tests/r5_loop.rs
cd handkit/fw-pico
HK_MD_ADDR=3 cargo build -j 4 --release --target thumbv8m.main-none-eabihf --bin hk_md
cargo build -j 4 --release --target thumbv8m.main-none-eabihf --bin hk_hub
python3 tools/elf2uf2.py target/thumbv8m.main-none-eabihf/release/hk_md ../../docs/handkit/firmware/hk_md.uf2
```

Feature flags: `std` turns on the R3 servo bus emulator and is required by the integration
tests (`tests/firmware.rs` and `tests/r5_loop.rs` declare `required-features = ["std"]`); without
it `cargo test` runs only the library tests. Use `--release` for `r5_loop` (20 kHz loops over
several seconds of model time; debug works but is slow). `--no-fail-fast` shows every target.

### Test result (2026-11-27, after the second review)

Both feature sets, `--release --no-fail-fast`:

| Command | lib | tests/firmware.rs | tests/r5_loop.rs | Total |
|---|---|---|---|---|
| `cargo test -p handkit-fw-core` (no features) | 57 pass | not built | not built | 57 / 0 / 0 |
| `cargo test -p handkit-fw-core --features std` | 57 pass | 20 pass | 10 pass, 0 fail, 2 ignored (`debug_trace`, `debug_hold`: printouts); `tests/bus_timing.rs` 2 pass | **89 / 0 / 2** (2026-11-27, twelve units) |

Also: `cargo build -p handkit-fw-core --target thumbv8m.main-none-eabihf` (no_std) builds,
`cargo check -p handkit-sim` and the sim's `fwloop` check pass, `hk_md` and `hk_hub` build and
both UF2s are regenerated.

### Twelve units (2026-11-27)

| Change | Where | Check |
|---|---|---|
| `N_UNITS` 12, `UNIT_NAMES[11]` = "TAB", `r5::TAB` = 11 with `UnitParams::FINGER` | `r5/mod.rs` | `unit_numbers_match_actuator_json` test |
| SETPOINTS 174 bytes (290 us), reply window 562 us, cycle 852 us (148 us left for the hub per 1 ms; the budget assert is now 860 us) | `r5/bus.rs` | bus tests, `tests/bus_timing.rs` |
| Host link `MAX_PAYLOAD` 160 to 192: UNITS is 168 bytes with twelve records and the deframer dropped it at 160 | `r5/link.rs` | new `units_frame_passes_the_deframer`; a compile-time assert ties `MAX_PAYLOAD` to `N_UNITS` |
| `HK_MD_ADDR` outside 1..=N_UNITS does not compile | `fw-pico/src/bin/hk_md.rs` | 13 fails, 12 builds |
| SIL with seven units closing together (five flexors, OPP, TAB) | `tests/r5_loop.rs` | 9.96 to 15.04 V; with 2 x J and 50 mOhm: 9.24 to 15.03 V, no ride-through |

Slot timing with twelve drivers (5 seeds x 120 ms): neighbours at most 0.998 us apart against
the 8.3 us gap, DE released at least 6.91 us before the next driver, 0 of 144,000 ticks lost.

### Second review fixes (`docs/handkit/review/electronics-2.md`)

| Finding | Fix | Result (numbers printed by the tests) |
|---|---|---|
| 1 Bus under-voltage: five units closing trip all at 9 V with +10 % J, a sixth unit or 50 mOhm | (a) drivers in the elbow cap with the 19.8 mF bank next to them, short leads (6 mOhm, was 25); (b) under-voltage foldback in every driver: motoring current falls from `V_FOLD` 10 V to zero at `V_FOLD_ZERO` 8 V, braking current untouched; (c) ride-through under `V_MIN` 7 V (bridge off, flag `UNDERVOLT`, no latched fault, no re-homing, resume at 7.5 V); (d) the hub in the SIL loop at 1 kHz with its 55 A budget, whose estimate now counts the rotor's shaft power (Kt iq w), not only the tendon's | `bus_holds_with_2x_inertia_six_units_and_50_mohm_together`: 2 x J, 6 units and 50 mOhm at once: bus 9.33 to 15.02 V, no unit in ride-through, all closed (slowest within 0.5 mm in 39.8 ms). One at a time: J x 1.1: 10.67 V; 6 units: 10.36 V; 50 mOhm: 9.37 V. Nominal five units: 10.78 to 15.01 V, supply peak 61.1 A (`five_units_closing_and_braking_together_on_the_elbow_bus`). `ride_through_keeps_the_unit_ready_and_resumes`: 20 ms at 6 V during a 60 N hold, no fault, tension back over 50 N |
| 3 RS-485 receive decodes at most every other SETPOINTS frame | `bus::Rx`: the frame length comes from the TYPE byte (174 or 22; 160 with eleven units), a CRC failure rescans from the frame's second byte; `hk_md` and `hk_hub` both use it | `rx_decodes_every_setpoints_frame_among_the_replies`: 200 cycles of SETPOINTS + 11 STATUS whose payloads hold the SYNC pair, 10 start offsets: every broadcast decoded, no sequence gap; one corrupted broadcast loses that frame only. The bus SIL runs every 1 ms frame through the encoder and each driver's `Rx`: 2,500 of 2,500 decoded |
| 4 Commutation on a stale angle for up to 20 bad frames | `Tracker::update` returns false for a CRC or field error, a jump over `SLEW_MAX` (0.05 rad, 6 x the worst tracking error at an impact) from the prediction, or the same count at over 150 rad/s; the driver turns the bridge off for that period (no steering on the old angle), resumes at the next good frame, faults after 20 in a row | `bad_encoder_frames_turn_the_bridge_off_within_one_frame` (CRC, jump, stale at speed: bridge off in the same period, driving again at the next; 21st bad frame faults) and `tracker_rejects_jumps_and_stale_frames_at_speed` |
| 5 Impact peak 137.9 N, test bound loosened to 225 N | The peak is physics (the rotor's momentum on the series tendon), not a firmware choice: the honest bound is now the design load `r5::F_IMPACT_DESIGN` = 170 N, asserted at 1, 1.25, 1.5 and 2 x J, and the steady pull stays under the 90 N cap | peaks 138.8 / 151.8 / 159.7 / 168.0 N at 1 / 1.25 / 1.5 / 2 x J; steady 81.3 N. FEA input: `docs/handkit/fea/load_cases-input.json` (170 N, factor 2) |

### First review fixes (`docs/handkit/review/electronics.md`)

The first review saw 70 / 3 / 1. The fixes, with the numbers the tests printed then (the
second review's changes moved some numbers: last 40 deg 21.8 ms, full flexion 36.0 ms):

| Review item | Fix | Result |
|---|---|---|
| Closure stopped at 21.45 of 22 mm | Move adds the tendon stretch at the observed tension (`TENDON_K` 20 kN/m) to the target and feeds 0.8 of the observed tension forward | full flexion 36.1 ms, last 40 deg 21.9 ms (targets 80 and 30) |
| 138.7 N against an 86 N cap at a stall | At an impact the Move profile restarts where the tendon is, so the PD brakes at once; while pressing, the PD sits at 90 % of the cap and the rotor-tendon mode (15 to 19 Hz) gets 150 N s/m of damping outside the clip; Force mode gets the same damping | steady stall pull 81 N, never over the cap after the impact; the first impact transient is 138 N at 0.94 m/s, under the momentum bound cap + v sqrt(k m) = 225 N (no current can stop the rotor's momentum: the tendon is sized for it, see `actuator-choice.md`) |
| `free_spin_reaches_no_load_speed` 10 % off | the current loop's output voltage is now placed at the rotor angle half a period ahead (`CurrentLoop::advance`, 1.5 periods on the RP2354A where duties load at the next period); the plant no longer brakes with the bridge off | passes within 5 % |
| Hold about 4 N after 0.5 s | peak current 34 A, caps 90 N peak / 40 N hold, `HOLD_AFTER_S` 1.5 s, I2t 1.6 s at 34 A, catch hold default 80 N at the peak cap | 80.5 N held from 0.2 s to 1.2 s (`catch_hold_keeps_the_peak_cap_over_one_second`): 10 to 11 N at the tip |
| Fixed 12 V bus in the SIL | `plant::Bus`: supply behind an ideal diode (62.5 A, cannot sink), 19.8 mF bank, chopper at 15.0 V; each plant reports its bus current; drivers read the bus voltage | then 10.91 to 14.91 V (superseded by the second review rows above) |
| Regeneration | `driver::regen_limit`: above 14.5 V the braking q current falls to zero at 16.5 V and up to 20 A of d current burns the energy in the copper; over-voltage trip 18 V (was 16) | unit test plus the two bus tests |
| Speed rests on an estimated inertia | `closure_time_against_rotor_inertia` (1, 1.25, 1.5, 2 x) and `r5::ident` (spin-up at 3 A and coast-down; the SIL recovers J within 5 %) | now 21.8 / 24.0 / 26.5 / 33.3 ms last 40 deg: asserted up to 1.5 x, 2 x reported |
| Supply budget 26 A | `hub::SUPPLY_A` 55 A (RSP-750-12) | `supply_budget_shares_current` |
| Wrist loops never home (sim request 2) | `UnitParams::closed_loop` (WFX, WDV, PRO): after Align the unit takes the present spool position as home and its walls are +-3.5 spool rad around it (+-21 mm on the 6 mm spool) | `wrist_loop_unit_homes_where_it_stands` |

### Answers to `docs/handkit/sim/fw_requests.md` (2026-11-27)

1. Spool travel unit: fixed (`x = spool * spool_r`); the closure and stall tests pass on it.
2. Closed-loop home: fixed as above. The unit must be powered with the joint at mid-travel
   (a jig or the hand held straight): there is still no absolute joint index (GAPS FW line).
3. Joint angle sensing: not done. No joint encoders in R5; the excursion-to-angle map with
   the wrist angle as input is welcome as a table, the hub would apply it.
4. Wrist feed-forward from the tendon tensions: not done (the hub has every `f_hat`; the
   moment arms wait for the frozen CAD routing).
5. Impedance gains: no clamp on `k` in the Impedance path, kept that way.

### fw-core API changes in R5 (for the simulator, `handkit/sim`)

- `UnitParams` gains `r_lead`, `l_lead` (per-phase lead to the elbow cap, 6 mOhm and
  0.25 uH since the second review; were 25 mOhm and 1.2 uH) and the helpers `r_total()`, `l_total()`; the current loop and the plant use the
  totals, the winding temperature uses `r_phase` only. `i_peak` 34 A, `f_cap_peak` 90 N
  (wrist 120), `f_cap_hold` 40 N (wrist 50).
- `foc::CurrentLoop` gains `advance` (periods, default 0.5).
- `plant::Plant` gains `i_bus` (A drawn from the bus in the last step); new `plant::Bus` with
  `Bus::R5` and `step(i_units, dt)`.
- `driver::regen_limit(iq_ref, w, vbus) -> (id_ref, iq_ref)`, constants `V_REGEN`,
  `V_REGEN_ZERO`, `I_DUMP`, `I_VECTOR_MAX`; `V_MAX` is 18 V.
- `muscle`: constants `DOB_GAIN`, `TENDON_K`, `FORCE_DAMPING`.
- `limits`: `HOLD_AFTER_S` 1.5 s, new `I2T_PEAK_S` 1.6 s.
- `hub::SUPPLY_A` 55 A; `catch::CatchCmd::hold_n` default 80 N (tendon N).
- New module `ident` (`SlopeFit`, `inertia`).
- Second review: `driver::V_FOLD`, `V_FOLD_ZERO`, `V_RESUME`, `ENC_BAD_MAX`; `V_MIN` 7 V
  is now a ride-through threshold, not a fault (`Fault::UnderVoltage` is no longer raised);
  `Driver::undervolt`, `undervolt_ticks`, `enc_rejects`; status flag bit 7 `UNDERVOLT`.
  `encoder::Tracker::update` returns `bool` (false: do not commutate), new
  `EncError::Implausible`, `SLEW_MAX`, `STALE_W`, `LOCK_N`, `Tracker::restart`, field
  `lock`. `bus::Rx` (`new`, `push`, `frame`, `reset`, `crc_errors`). `plant::Bus::ELBOW`
  (20 mOhm supply path). `r5::F_IMPACT_DESIGN` 170 N. The hub's supply estimate is
  (Kt iq w + 1.5 iq^2 R) / Vbus.
`cargo check -p handkit-sim` passes with these changes (2026-11-27).

### Not verified (R5)

- Nothing ran on hardware: the UF2s are compiled, not flashed. No HIL.
- The plant's numbers: rotor inertia, Kt from KV, tendon stiffness, cycloid efficiency, phase
  inductance and the lead inductance are model values (measure: `r5::ident`, a locked-rotor
  pull, a tendon pull on a scale).
- The SSI link over 0.3 m of ribbon at 1.5 MHz, the 6 Mbit/s bus slots, DE turn-around.
- Slot timing (review 2): replies are still scheduled from the polling loop, which stops
  during the tick; the 8 us guard may be less than that jitter. PIO or DMA for the UART is
  the fix, not done.
- The bus model has no wiring inductance and no capacitor ESR, and the supply is an ideal
  source clamped at 62.5 A: the RSP-750's overload mode (constant current or hiccup) was not
  read. Rotor inertia is still an estimate.
- The RP2354A timing budget of one 50 us period (SSI 16 us plus the float FOC) is estimated,
  not measured.

---

## R3 (superseded hardware; fw-core R3 modules kept)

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
