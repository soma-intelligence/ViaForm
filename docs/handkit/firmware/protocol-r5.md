# HandKit R5 protocols: host link v5 and the RS-485 driver bus

Source of truth: `handkit/fw-core/src/r5/link.rs` (host link) and `handkit/fw-core/src/r5/bus.rs`
(driver bus). Both are pure Rust and covered by the fw-core unit tests. The R3 host protocol
(frame VER 1, Feetech servos) is in `protocol.md`; the frame layout below is the same.

## Topology

```
 host (USB CDC, VID 0x1209 PID 0x0005) --- HK-HUB (Pico 2, elbow cap)
                                              | RS-485, 6 Mbit/s half duplex, 1 kHz cycle
                                              +-- HK-MD 1 -- HK-MD 2 -- ... -- HK-MD 12 (JP1 = 120 ohm on the last)
                                              | RUN (5 V while the e-stop loop is closed)
                                              | VM relay (12 V)
```

Unit addresses 1 to 12 follow `actuator.json` `units` (1 FDP2, 2 FDP3, 3 FDP4, 4 FDP5, 5 EDC,
6 FPL, 7 EPL, 8 OPP, 9 WFX, 10 WDV, 11 PRO, 12 TAB). TAB (thumb abduction, the second
motorised thumb axis) was added on 2026-11-27 with the next free address, so units 1 to 11
kept theirs. The address is set at build time (`HK_MD_ADDR=n cargo build ... --bin hk_md`);
an address outside 1 to 12 does not compile.

## Host link (USB CDC), version 5

Frame: `MAGIC(0x56 0x46) VER(5) TYPE(u8) SEQ(u16) LEN(u16) PAYLOAD CRC16`, little-endian,
CRC-16/CCITT-FALSE over every byte before it. Payload at most 192 bytes (160 until 2026-11-27; UNITS is 168 bytes with twelve units). The parser
resynchronises on MAGIC after any error.

Host to hub:

| Type | Name | Payload |
|---|---|---|
| 0x01 | HELLO | empty; the hub answers HELLO_REPLY |
| 0x02 | ARM | u8: 1 arm, 0 disarm (not armed: every unit Off) |
| 0x04 | UNITS | 12 x 14-byte unit records (same layout as the bus, below): direct setpoints, used in `Track` and for the wrist units |
| 0x05 | CATCH | 8 bytes: mode u8 (0 Track, 1 Preshape, 2 Anticipate, 3 Hold, 4 Open), aperture u8 (/255, 0 closed), ttc u16 (ms to contact from receipt), close_to u8 (/255 of full flexion), hold u8 (tendon N, default 80), give u8 (ms), reserved u8 |
| 0x20 | ESTOP | empty: RUN low and VM off at once |
| 0x21 | CLEAR | empty: clears unit faults (the hub forwards bit 0 of `cmd`) |

Hub to host:

| Type | Name | Payload |
|---|---|---|
| 0x81 | HELLO_REPLY | fw u16, units u8, bus baud u32 |
| 0x12 | STATE | every 1 ms: t_ms u32, phase u8, flags u8 (bit 0 armed, bit 1 estop, bit 2 host timeout), supply_a u8 (0.25 A), then 12 x 10 bytes (127 bytes in all): x u16 (um), v i16 (mm/s), f i16 (0.01 N), iq i16 (0.01 A), t_winding u8 (deg C), state<<4 or flags low nibble u8 |
| 0x30 | FAULT | code u8, unit u8 |

Host silence: after 100 ms a `Track` catch goes to `Hold` (a held object is not dropped);
after 2 s the hub disarms.

## Driver bus (RS-485)

6 Mbit/s 8N1, one ribbon pair inside the elbow cap (A and B side by side, a few centimetres
per hop). Every 1 ms the hub broadcasts SETPOINTS; each driver answers STATUS in
its own slot, 20 us + 45 us x (address - 1) after the end of the broadcast (its last stop
bit; `bus::slot_start_us`). No collisions, no arbitration. The first 20 us cover the UART
receive timeout (5.3 us) that marks the frame end on every driver and the handler that
decodes it and encodes the reply. The hub listens for `bus::reply_window_us()` = 562 us
(517 us with eleven units).

`SYNC(0xA5 0x5A) TYPE ... CRC16` (CRC-16/CCITT-FALSE over every byte after SYNC).

SETPOINTS (0x01), 174 bytes, 290 us: seq u8, then 12 unit records of 14 bytes:

| Offset | Field | Unit |
|---|---|---|
| 0 | mode u8 | 0 Off, 1 Move, 2 Impedance, 3 Force |
| 1 | cmd u8 | bit 0: clear fault |
| 2 | x u16 | um of tendon excursion (finger target in Move: the driver adds the tendon stretch) |
| 4 | v i16 | mm/s (speed limit in Move and Force, feed-forward in Impedance) |
| 6 | k u16 | 10 N/m (Impedance) |
| 8 | b u16 | 0.1 N s/m (Impedance) |
| 10 | f i16 | 0.01 N (target in Force, feed-forward in Impedance) |
| 12 | f_max u8 | N (0 = the unit's own cap: 90 N fingers, 120 N wrist) |
| 13 | share u8 | 0.25 A of phase current from the hub's 55 A supply budget (0 = none) |

STATUS (0x81), 22 bytes, 37 us in a 45 us slot: addr u8, seq u8, state u8 (0 Calibrate,
1 Align, 2 Home, 3 Ready, 4 Fault, 5 Stopped), flags u8 (bit 0 impact, 1 saturated,
2 derating, 3 hold cap, 4 bus timeout, 5 RUN low, 6 homed, 7 under-voltage ride-through:
bus under 7 V, bridge off, no fault), fault u8 (1 over-current, 2 under-voltage (no longer
raised since the second review: ride-through instead), 3 over-voltage (18 V), 4 encoder
(more than 20 bad frames in a row), 5 over-temperature, 6 align), x u16 (um),
v i16 (mm/s), f i16 (0.01 N, series-elastic estimate), iq i16 (0.01 A), t_winding u8,
t_board u8, vbus u8 (0.1 V).

Cycle: 290 us of SETPOINTS, then 20 us to slot 1 and 11 x 45 us to slot 12, its 37 us reply
and a 10 us turnaround: 852 us of the 1 ms period. The hub has the other 148 us for the host
bytes, `Hub::cycle` and the STATE frame (not measured on the Pico 2).

Receiving: every node hears every frame (its RE is tied low), and STATUS payloads can contain
the SYNC pair. `bus::Rx` takes the frame length from the TYPE byte (0x01: 174, 0x81: 22,
anything else: resync) and, when a CRC fails, rescans the stored bytes from the second one,
so a false SYNC never swallows the next broadcast. Every SETPOINTS frame decodes
(`rx_decodes_every_setpoints_frame_among_the_replies`). The drivers and the hub use it. A driver that hears no SETPOINTS for 20 ms
holds its tendon where it is at the hold cap and sets the bus-timeout flag.

## Safety lines (not frames)

- RUN: 5 V from the hub while the e-stop loop is closed and the hub is armed. Each driver
  reads it every 50 us PWM period and disables its bridge in the same period when it drops
  (`estop_cuts_the_bridge_in_one_period`). A 20k pull-down on HK-MD-L makes a cut ribbon read
  as stop.
- VM relay: the e-stop's first NC contact is in series with the relay coil, so the button cuts
  12 V even if the hub hangs.

## Not verified

The bus has not run on hardware: 6 Mbit/s on the THVD1450DGKR, the 45 us slots and the
encoder SSI over 0.3 m of ribbon are checked by arithmetic and host tests only. Since
2026-11-27 the driver schedules its reply from interrupts (RX timeout timestamp, TIMER1 alarm
for the start and for the DE release, `r5::slot`): the timing model `tests/bus_timing.rs`
gives at most 1.0 us between the start errors of two neighbours (analytic bound 1.5 us)
against the 8.3 us gap, DE released at least 6.9 us before the next unit drives, and no
control tick lost. The cycle costs in that model are estimates; a logic analyser on DE and
A/B confirms them (`docs/handkit/pcb/rs485-jitter.md`).
