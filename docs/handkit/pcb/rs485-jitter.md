# RS-485 slot timing: jitter bound

Written 2026-11-27 by the electronics workstream. These are bounds worked out from the code. No
scope trace exists yet.

## The schedule

`fw-core r5::bus`: 6 Mbit/s, 8N1, one pair through the 12 drivers (11 until
2026-11-27, when the thumb got its second motorised axis, TAB).

| Item | Time |
|---|---|
| SETPOINTS broadcast, 174 bytes | 290 us |
| STATUS reply, 22 bytes | 36.7 us |
| Slot pitch (`SLOT_US`) | 45 us |
| Gap between two neighbouring replies | 45 - 36.7 = **8.3 us** |
| Unit n starts at | end of broadcast + 20 + 45 (n - 1) us (`bus::slot_start_us`; was + 5 with the polled loop) |
| Last reply ends | 290 + 20 + 11 x 45 + 36.7 = 842 us; with the 10 us turnaround 852 us, 148 us before the next broadcast |

Every driver measures its slot from the same event, the end of the broadcast. So hub-side
jitter (when the broadcast starts) moves all slots together and cannot cause a collision. Wire
delay (under 0.5 m of cable in the cap, about 2.5 ns) and the THVD1450 driver enable time (tens
of ns) are negligible. Crystal error (50 ppm over 800 us) is 0.04 us. The only real term is how
late each driver sees the end of the broadcast (d1) and how late it starts its reply (d2).
Two neighbours collide when the earlier unit's lateness exceeds the later unit's by more than
the 8.3 us gap.

## Bound for the current `hk_md` (polled)

`hk_md` drains the UART and checks the reply time only in the gap between control ticks. During
a tick (ADC, encoder, `Driver::tick`, PWM update) nothing on the bus is serviced:

| Tick part | Time at 150 MHz |
|---|---|
| MT6701 SSI, bit-banged (100 + 24 x 100 cycles) | 16.7 us |
| ADC, four blocking conversions | 8 us |
| `Driver::tick` (FOC, limits, muscle; not measured) | 5 to 10 us, estimate |
| Three PWM updates | about 1 us |
| **T_tick** | **about 31 to 36 us** of the 50 us period |

Both d1 and d2 lie between 0 and T_tick. The reply start of one unit therefore spreads over
**up to about 70 us** (2 x T_tick + 1 us timer step). Neighbours can be about 70 us apart in
the worst case, far over the 8.3 us gap. Collisions are possible. CRC and the hub's
per-unit timeout catch them as lost status frames, not as wrong data, but the slot plan is not
guaranteed.

A second effect: the reply is sent with a busy-wait until the UART is idle (36.7 us), and the
loop then misses the next PWM period top (its detection needs a sample within 1.3 us of the
top). One control tick in 20 is skipped every millisecond, and the current loop then runs a
100 us step. The fw-core SIL does not model this.

## Interrupt timing (built 2026-11-27)

Code: `handkit/fw-core/src/r5/slot.rs` (timing rules and cycle costs), `handkit/fw-pico/src/bin/hk_md.rs`
(handlers), model `handkit/fw-core/tests/bus_timing.rs`.

| Level | Source | Work |
|---|---|---|
| P0 | TIMER1 ALARM0, ALARM1 (12 MHz ticks, 83 ns) | DE high, 22 bytes into the 32-byte TX FIFO, ALARM1 set; then DE low 0.5 us after the last stop bit |
| P1 | UART0 level (16 bytes) and RX timeout | level: 15 bytes through `bus::Rx` (one always stays in the FIFO); timeout: TIMER1 read first, FIFO drained, record decoded, STATUS encoded, ALARM0 = frame end + `slot_start_us(addr)`; an alarm under 0.5 us ahead is dropped and counted, never sent late |
| thread | latched wrap flag of PWM slice 5 | control tick; setpoint and status mailboxes swapped under BASEPRI = P1 (P0 never masked) |

Other parts: `bus::Rx` now updates its CRC byte by byte (table CRC, O(1) per byte) so the
interrupt cost per byte is fixed; `bus::decode_unit` skips the second CRC pass. PWM slice 5
runs as a plain up-counter over the same 7500 cycles and starts in the same EN write as the
three motor slices, so its wrap falls on their top and the thread sees it as a latched flag
(the old counter poll could miss the top when an interrupt took the CPU). The vector table and
the three handlers are in SRAM (checked in the ELF: `TIMER1_IRQ_0` at 0x20000000,
`UART0_IRQ` at 0x20000064).

### Bound

Terms that vary from cycle to cycle or from unit to unit (everything fixed is the same on
every unit and cancels):

| Term | Bound |
|---|---|
| RX timeout detection (whole bit periods) | 0.17 us |
| P1 entry: late arrival, SRAM contention, BASEPRI section (26 + 90 cycles) | 0.77 us |
| TIMER1 quantisation (timestamp floor, alarm on a tick edge) | 0.17 us |
| P0 entry (26 cycles) | 0.17 us |
| first start bit waits for the transmitter bit clock | 0.17 us |
| crystal, 2 x 50 ppm over 515 us | 0.05 us |
| **Spread of one unit's reply start** | **1.49 us** |

Two neighbours therefore differ by at most 1.49 us, against the 8.3 us gap (the 3 us target
holds with a factor 2). The model runs the twelve drivers and the hub for 5 seeds x 120 ms
(random tick phase and length 31 to 36 us per driver, random entry latencies, crystal error,
hub jitter of +-20 us, every unit hearing all frames): worst neighbour difference **0.998 us**,
worst spread 1.18 us (inside the bound), DE released at least **6.9 us** before the next unit
raises its own, no reply dropped, **no control tick lost** (144,000 ticks), longest tick
47.2 us after its wrap (period 50 us), tick start delayed by at most 6.9 us by the bus
handlers. (Eleven drivers, before the change: 1.005 us, 132,000 ticks, 0 lost.) The same bus with the polled loop gives neighbours up to 67.7 us apart and every
reply blocking one period top (`polled_loop_overruns_the_gap`).

### What is not proven

- The hub's share of each 1 ms with twelve units (148 us for the host bytes, `Hub::cycle` and
  the STATE frame) is not measured on the Pico 2.
- The cycle costs are counted, not measured. The late check makes a slow P1 handler cost a
  reply, not a collision. A logic analyser on DE (all units) and A/B confirms the slot plan.
- The tick has 2.2 us of margin in the worst model window (36 us tick plus the broadcast's
  level handlers and the reply). A longer `Driver::tick` would overrun; the next step is the
  MT6701 read by PIO (16.7 us of the tick is the bit-banged SSI).
- The current samples move by up to 7 us when a bus handler runs at the wrap. Low sides are
  on for (1 - duty) x 50 us around the top, so at duty over about 0.7 a late sample can fall
  outside the window. Fix when needed: start the ADC from a DMA channel paced by the slice 5
  wrap (hardware trigger, no CPU).
