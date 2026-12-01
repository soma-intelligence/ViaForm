# ViaForm probe protocol, version 1

This document defines how a ViaForm sensor hub (the K1 kit, E1 prototype first) talks to a host
(the ViaForm app on iPhone, iPad or Mac) over Bluetooth Low Energy. The hub samples its probes,
frames the raw codes, keeps every frame in a ring buffer until the host acknowledges it, and
replays what the radio lost. The host converts the codes to SI values with the calibration each
probe carries, maps the hub clock to its own, and writes a `viaform.measure/1` record.

Two implementations follow this document and share its reference vectors (section 12):

- `probe/` (Rust crate `viaform-probe`): host side, and a simulated hub.
- `hardware/sensor-kit/firmware/viaform_hub/` (Arduino sketch for the XIAO ESP32-S3): hub side.

Conventions: multi-byte integers are little-endian. "CRC" is CRC-16/CCITT-FALSE (poly `0x1021`,
init `0xFFFF`, no reflection, no final XOR; check value of `"123456789"` is `0x29B1`), computed
over every byte before it and stored little-endian. Times on the hub are microseconds since hub
boot on the hub crystal ("hub clock"); times on the host are nanoseconds ("host clock").

## 1. Model

- A **hub** has numbered **ports**. Port 0 is the hub itself (its BME280 for ambient
  conditions). Ports 1 to 3 take probes on the E1 prototype.
- A **probe** has one or more **channels**, numbered by `voie` (0, 1, ...). A channel is one
  quantity sampled by one converter input.
- Each probe carries a **descriptor** (section 4): model, serial, channels, units, ranges and
  calibration. On K1 it lives in a 24C32 EEPROM on the probe. Without one the hub serves a
  nominal descriptor built from datasheet values.
- The hub ticks at **160 Hz** (6250 us). A channel samples at a rate that divides 160 and does
  not exceed its `max_rate_hz`.

## 2. GATT

One primary service. The UUIDs are provisional (not registered); every one ends in
`-7072-6f62-6500-766961666f72` ("probe" + "viaform" in ASCII).

| Characteristic | UUID | Properties | Content |
|---|---|---|---|
| service | `56460001-...` | | |
| `hub_info` | `56460002-...` | read | CBOR map (4.5) |
| `ports` | `56460003-...` | read | port table (4.6) |
| `descriptor` | `56460004-...` | write, read | chunked descriptor read (4.7) |
| `control` | `56460005-...` | write (encrypted, MITM), indicate | signed commands (8), responses |
| `stream` | `56460006-...` | notify | data, gap, event, heartbeat frames (5) |
| `clock` | `56460007-...` | write without response, notify | ping, echo (9) |

**Discovery.** The hub advertises the service UUID and the name `ViaForm XXXX` (4 hex digits of
its serial). The host scans for the service UUID, connects, asks for a 247-byte ATT MTU, then
reads `hub_info`, `ports` and every descriptor before it starts a session. The hub asks for a
15 to 30 ms connection interval, no peripheral latency and a 4 s supervision timeout, and asks
again when the central refuses.

**Pairing.** `control` needs an encrypted, authenticated link: LE Secure Connections with a
6-digit passkey (bonding, MITM). The E1 firmware draws a passkey on first boot, keeps it in flash
and prints it on the USB console; a hub with a display would show it. Encryption protects the
link; the command key (8.3) protects the commands themselves, also against another bonded
central.

## 3. Sessions

1. Connect, read `hub_info` (new `nonce` on every connection), `ports`, descriptors.
2. `START` the channels and rates wanted. The hub resets its ring: sequence numbers restart at 0
   and the first frame is an `EVENT start`.
3. The hub notifies frames on `stream`. The host sends `ACK` about once a second with the highest
   sequence number up to which it holds everything.
4. After a dropout the host reconnects and sends `RESUME` with the same number: the hub replays
   from the next frame (section 7).
5. `STOP` flushes the open frames and adds an `EVENT stop`. The ring keeps the session until the
   next `START`, so a late host can still collect it.

## 4. Probe descriptor

### 4.1 Encoding

CBOR (RFC 8949) maps with **integer keys**, at most 2046 bytes, so a descriptor fits a 24C32
with its 4-byte header. Optional fields may be absent or `null`. Floats are CBOR floats (any
width); text is UTF-8.

**Probe** (map):

| Key | Field | Type | Meaning |
|---|---|---|---|
| 0 | `v` | uint | descriptor version, `1` |
| 1 | `model` | text | probe model, e.g. `VF-BRIDGE-2` |
| 2 | `serial` | text | probe serial |
| 3 | `hw_rev` | text | hardware revision |
| 4 | `chip` | text | converter, e.g. `ADS1220` |
| 5 | `made` | text? | manufacture date `YYYY-MM-DD` |
| 6 | `channels` | array of channel | at least one, `voie` unique |

**Channel** (map):

| Key | Field | Type | Meaning |
|---|---|---|---|
| 0 | `voie` | uint | channel number on the probe |
| 1 | `quantity` | text | `force`, `strain`, `temperature`, `current`, `voltage`, `pressure`, `ratio`, ... |
| 2 | `unit` | text | output unit of the calibration (`N`, `m/m`, `degC`, `A`, `V`, `Pa`, `%`) |
| 3 | `label` | text? | human label |
| 4 | `max_rate_hz` | uint | highest rate the hub accepts for it |
| 5 | `range` | [float, float] | rated range in `unit`; full scale = larger absolute end |
| 6 | `raw_bits` | uint | bits of the raw code |
| 7 | `calibration` | calibration? | raw code to `unit` |

**Calibration** (map):

| Key | Field | Type | Meaning |
|---|---|---|---|
| 0 | `id` | text | calibration identifier |
| 1 | `date` | text | `YYYY-MM-DD` |
| 2 | `valid_until` | text? | `YYYY-MM-DD` |
| 3 | `method` | text | `factory`, `comparison`, `deadweight`, ... (a `viaform.measure` method) |
| 4 | `coeffs` | [float] | polynomial, ascending: `value = c0 + c1 raw + c2 raw^2 ...`; at least 2, `c1 != 0` |
| 5 | `u` | float | combined standard uncertainty, in `unit` |
| 6 | `k` | float | coverage factor stated with it (0 < k <= 10) |
| 7 | `certificate` | text? | certificate reference |
| 8 | `issuer` | text? | who calibrated |
| 9 | `traceability` | text? | `none`, `internal`, `accredited`, `national` |
| 10 | `budget` | [[text, float, bool]]? | lines `[source, u, type_a]`, `u` in `unit` |

### 4.2 Units and conversion

The raw code of a sample is an `int32` (section 5). The host converts it with the polynomial,
then to SI with the `viaform.measure` unit table (`degC` to K, `%` to the ratio 1, and so on).
A tare, when set, is subtracted in SI.

### 4.3 Uncertainty

The standard uncertainty of one reading combines (GUM, root sum of squares): the calibration
budget (`budget` lines, or `u` alone), and the resolution of one code, rectangular,
`|slope| / sqrt(12)` where `slope = d value / d raw` at the reading. A type A line (the standard
deviation of a steady reading) is added when the host measured it. Records state `k = 2`.

### 4.4 Nominal descriptors (K1)

Without an EEPROM the hub serves a nominal descriptor: datasheet resolution and accuracy,
`method = factory`, `traceability = none`, `certificate = NOMINAL`, date of the firmware tables.
The probe serial is `E1` + 4 hex digits of the hub serial + `P` + port (8 characters); port 0 uses
the hub serial. The Rust function `kit::builtin_descriptor` is the reference; the firmware carries
its output (`vf_tables.h`, from `cargo run --example firmware_tables`) with the 4 serial digits
patched in place.

| Port | Model | Chip | Channels |
|---|---|---|---|
| 0 | `VF-HUB-AMB` | BME280 | 0 temperature degC, 1 pressure Pa, 2 humidity %, 1 Hz max |
| 1 | `VF-BRIDGE-2` | ADS1220 | 0 load cell N (5 kg, 2 mV/V), 1 quarter bridge m/m (GF 2.0), 80 Hz max |
| 2 | `VF-TC-2` | MAX31856 x2 | 0 and 1 type K degC, 10 Hz max |
| 3 | `VF-PWR-1` | INA228 | 0 current A (15 mOhm shunt), 1 bus voltage V, 160 Hz max |

### 4.5 `hub_info`

CBOR map, integer keys:

| Key | Field | Type |
|---|---|---|
| 0 | `protocol` | uint, `1` |
| 1 | `model` | text, `VF-HUB-1-E1` |
| 2 | `serial` | text, 4 hex digits |
| 3 | `firmware` | text |
| 4 | `battery` | uint % or `null` (USB powered) |
| 5 | `caps` | uint bits: 0 Wi-Fi, 1 PSRAM, 2 IMU, 3 BME280, 4 knock input |
| 6 | `ring_frames` | uint, frames the ring holds (at most 32768) |
| 7 | `nonce` | uint32, renewed on every connection |
| 8 | `key_set` | bool, a command key is set |

### 4.6 `ports`

`COUNT u8`, then per port `PORT u8 | STATE u8 | LEN u16 | CRC u16` (length and CRC of the
descriptor served). States: 0 empty, 1 EEPROM, 2 built-in (nominal), 3 chip missing, 4 EEPROM
corrupt. The host compares `LEN` and `CRC` with its cache and reads only what changed.

### 4.7 Reading a descriptor

Write `PORT u8 | OFFSET u16` to `descriptor`, then read it:
`PORT u8 | TOTAL u16 | OFFSET u16 | CRC u16 | DATA` with at most 232 bytes of data from
`OFFSET`. Repeat with `OFFSET += len(DATA)` until `TOTAL`, then check the CRC of the whole.

### 4.8 EEPROM layout

`LEN u16 | CRC u16 | CBOR (LEN bytes)` from address 0. `LEN = 0xFFFF` or `0` means blank. The hub
writes the body first and the header last, so an interrupted write fails the CRC instead of
serving half a descriptor.

## 5. Stream frames

Every frame: `MAGIC 'V' 'F' (0x56 0x46) | VER u8 = 1 | TYPE u8 | ... | CRC u16`. One frame per
notification; a host must also accept several frames back to back.

| Type | Name | Layout (after `MAGIC VER TYPE`) | Bytes |
|---|---|---|---|
| `0x50` | DATA | `SEQ u16, PORT u8, VOIE u8, T0_US u64, DT_US u32, N u8, N x RAW i32, CRC` | 23 + 4N |
| `0x51` | GAP | `SEQ u16, PORT u8, VOIE u8, T0_US u64, COUNT u32, REASON u8, CRC` | 23 |
| `0x52` | EVENT | `SEQ u16, KIND u8, PORT u8, VOIE u8, T_US u64, VALUE i32, CRC` | 23 |
| `0x53` | HEARTBEAT | `LAST_SEQ u16, T_US u64, BATTERY u8, OLDEST_SEQ u16, UNACKED u16, FLAGS u8, CRC` | 22 |

**DATA.** `N` samples (1 to 55, so 243 bytes fit a 247-byte MTU) of one channel on a uniform
grid: sample `i` is at `T0_US + i DT_US`, the tick its conversion started. The hub packs
`max(1, rate / 10)` samples per frame, about 10 frames per second per channel.

**GAP.** Samples that will never exist. Reasons: 1 ring full (samples never framed), 2 sensor
timeout (`COUNT` samples skipped from `T0_US`), 3 resume too old (section 7).

**EVENT.** Kinds: 1 knock (piezo input), 2 flash (LED, `VALUE` = ms), 3 button, 4 tare
(`PORT`, `VOIE` of the channel), 5 start, 6 stop. `T_US` is the hub time of the event.

**HEARTBEAT.** About once a second while connected, **not sequenced**. `LAST_SEQ` is the last
sequenced frame handed to the radio before it; a host that has not seen it knows the tail of a
burst was lost. `BATTERY` is % or 255 (unknown). `FLAGS`: bit 0 streaming, bit 1 link encrypted,
bit 2 key set, bit 3 ring overflowed since `START`.

## 6. Sequence numbers and reassembly

DATA, GAP (reasons 1 and 2) and EVENT frames carry `SEQ`, one counter per session from 0,
wrapping at 65536. The host unwraps each `SEQ` next to the newest one seen (the candidate in
`{base - 65536, base, base + 65536}` closest to it); the ring never holds more than 32768 frames,
half the space, so this is never ambiguous.

The host keeps the set of missing numbers. A frame that fills a hole is a replay; a duplicate is
ignored. `contiguous` is the highest number up to which every frame arrived or is known lost: the
value for `ACK` and `RESUME`. Samples of a channel are stitched in time order; where the time of
the next frame is not the end of the previous one, the host records a hole (start time and
number of samples) and the record switches to explicit timestamps.

## 7. Ring buffer and resume

The hub stores every sequenced frame in a ring (E1: 16384 frames in PSRAM, about 4 MB and four
minutes of a full K1 session; 512 frames without PSRAM). When full, the oldest frame is
overwritten; if it was not acknowledged, heartbeat flag bit 3 is set.

- `ACK s`: frames up to `s` are safe on the host; the hub may overwrite them silently.
- Disconnect: the hub rewinds its send pointer to the frame after the last `ACK` (the last
  connection event may never have reached the host).
- `RESUME s`: send from `s + 1`. If `s + 1` is older than the oldest frame still held, the hub
  first sends one **unsequenced** GAP with `REASON 3`, `PORT = VOIE = 0xFF`, `T0_US = 0`,
  `SEQ` = the first lost frame (low 16 bits) and `COUNT` = the number of lost frames, then
  continues from the oldest frame it has. The host marks those frames lost for good.

## 8. Commands

### 8.1 Layout

Written to `control`:

```text
MAGIC 'VF' | VER u8 | TYPE u8 | SEQ u16 | LEN u16 | PAYLOAD (LEN) | MAC (16) | CRC u16
MAC = HMAC-SHA256(key, nonce_le32 || bytes[0 .. 8 + LEN]) truncated to 16 bytes
```

`nonce` is `hub_info.nonce`, so a command recorded on one connection cannot be replayed on the
next. Within a connection the hub refuses a `SEQ` that is not after the last accepted one
(modulo 65536). A command fits one 244-byte write: `LEN <= 218`.

| Type | Name | Payload |
|---|---|---|
| `0x60` | START | `K u8`, then K x `PORT u8, VOIE u8, RATE_HZ u16` (rate 0 = off), K <= 16 |
| `0x61` | STOP | none |
| `0x62` | ACK | `SEQ u16` |
| `0x63` | RESUME | `SEQ u16` |
| `0x64` | TARE | `PORT u8, VOIE u8` (the hub logs an EVENT tare; the host zeroes) |
| `0x65` | LED | `R u8, G u8, B u8, FLASH_MS u16` (flash > 0: one flash, logged as EVENT flash) |
| `0x66` | WRITE_DESCRIPTOR | `PORT u8, OFFSET u16, TOTAL u16, CHUNK` (chunks in order from 0) |
| `0x67` | KEY_SETUP | `KEY (32)`, signed with that same key |

### 8.2 Response

The hub indicates on `control`: `MAGIC VER 0x6F | SEQ u16 | STATUS u8 | CRC` (9 bytes), `SEQ`
copied from the command. Statuses: 0 ok, 1 bad CRC, 2 bad MAC, 3 replay, 4 bad payload,
5 unsupported rate, 6 no key, 7 busy, 8 EEPROM error, 9 unknown command.

`START` answers 5 when a rate does not divide 160 or exceeds `max_rate_hz`, 4 for an unknown
channel. `WRITE_DESCRIPTOR` writes the EEPROM when the last chunk arrives and answers 8 if it
fails.

### 8.3 Command key

A 32-byte key shared by the hub and the host, set once with `KEY_SETUP`. Without a key every
other command answers 6. With a key `KEY_SETUP` answers 7. On the E1 firmware `KEY_SETUP` is
also refused unless the BOOT button was held at reset (a 120 s setup window), and the USB console
command `key-reset` forgets the key: both need physical access.

## 9. Clock synchronisation

The record needs sample times on the host clock to within a stated uncertainty.

**Pings.** The host writes `PING` to `clock`: `MAGIC VER 0x70 | ID u32 | T_HOST_NS u64 | CRC`
(18 bytes). The hub notes the arrival time, answers at once with `ECHO`:
`MAGIC VER 0x71 | ID u32 | T_HOST_NS u64 | T_RX_US u64 | T_TX_US u64 | CRC` (34 bytes). The host
notes its receive time. Each exchange gives `rtt = (t_recv - t_send) - (t_tx - t_rx)` and an
offset estimate at the midpoint. iOS exposes no radio timestamps, so queueing inflates many
round trips: the host keeps the tenth with the shortest `rtt` and fits
`host - hub = a + b (hub - hub0)` by least squares (`-b` is the hub drift). Standard
uncertainty: `u = sqrt(residual^2 + (rtt_min / 2 / sqrt(3))^2)` (path asymmetry, rectangular).
One ping a second over a session is enough; in simulation the drift comes out within 2 ppm.

**Knock and flash.** A physical event seen by both clocks measures the offset directly: a tap
on the part felt by the hub's piezo (EVENT knock) and heard by the phone microphone, or the hub
LED (`LED` with `FLASH_MS`, EVENT flash) filmed by the phone camera. Each event gives a residual
against the ping model; their mean corrects the offset, with
`u = sqrt(sd^2 / n + u_detect^2)` (`u_detect`: the audio onset or video frame accuracy, at
least 1 ns). The record names the method (`ble_ping` or `event`) and its uncertainty.

## 10. Record

A session becomes a `viaform.measure/1` record of kind sensor stream: one channel per sampled
probe channel, values in SI, uncertainty from 4.3 with `k = 2`, instrument `probe-<channel id>`
with the descriptor's certificate and traceability, timing `Uniform` when continuous and
`Explicit` around holes, clock sync from section 9. Port 0 (BME280) fills `conditions`. The
crate checks the record against `viaform-measure` and writes it as canonical JSON.

## 11. Security notes

- Commands are authenticated (HMAC-SHA256, per-connection nonce, increasing `SEQ`), not
  encrypted beyond the link layer. Stream data is not signed: a record states its provenance
  through the instrument and calibration, not through a signature of the samples.
- Constant-time MAC comparison on both sides.
- The E1 firmware stores the key in NVS without flash encryption: someone with the board and a
  USB cable can read it. A production hub needs flash encryption and secure boot.

## 12. Reference vectors

Key: 32 bytes of `0x07`. Nonce: `0xDEADBEEF`. Each line is `name hex`. The Rust test
`golden_vectors_match_the_protocol_document` checks that every vector below appears here, and the
firmware host test (`hardware/sensor-kit/firmware/test`) re-encodes each one byte for byte.

```text
data 564601500201010040420f0000000000d430000004640000009cffffffffff7f00000080ff96bb
gap 564601510002ffff00000000000000000c000000037fec
event 564601520700010000802d4e00000000000000000008e5
heartbeat 564601530700808d5b0000000000ff0000030005f277
ping 564601700100000000ca9a3b0000000005cd
echo 564601710100000000ca9a3b000000004016400000000000d616400000000000940d
response 5646016f010000d04d
cmd_start 56460160010009000201005000030050000920975809a74ff0aa741222644381f1784c
cmd_ack 56460162020002001000a51b5e6162043a75b6a3e3c09e67930b89fb
hub_info a80001016b56462d4855422d312d45310264374633410365302e312e3005181a06198000071adeadbeef08f5
ports 0200025001efbe010100023412
```

What they hold:

- `data`: seq 258, port 1, voie 0, t0 1 000 000 us, dt 12 500 us, raw `[100, -100, i32::MAX, i32::MIN]`.
- `gap`: unsequenced resume-too-old, first lost frame 512, 12 frames.
- `event`: seq 7, knock at 1 311 604 736 us.
- `heartbeat`: last 7, t 6 000 000 us, battery unknown, oldest 0, 3 unacked, streaming and key set.
- `ping` / `echo`: id 1, host 1 s; hub rx 4 200 000 us, tx 4 200 150 us.
- `response`: seq 1, ok.
- `cmd_start`: seq 1, port 1 voie 0 at 80 Hz and port 3 voie 0 at 80 Hz.
- `cmd_ack`: seq 2, ack 16.
- `hub_info`: `VF-HUB-1-E1`, serial `7F3A`, firmware `0.1.0`, no battery, caps 26, 32768 frames, nonce `0xDEADBEEF`, key set.
- `ports`: port 0 built-in, 336 bytes, CRC `0xBEEF`; port 1 EEPROM, 512 bytes, CRC `0x1234`.
