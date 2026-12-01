// ViaForm probe protocol, firmware side: frames, commands, CBOR hub info (probe/PROTOCOL.md).
// Pure C++ (no Arduino header): the host test in ../test builds it with any C++17 compiler.
// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once

#include <stddef.h>
#include <stdint.h>

namespace vf {

constexpr uint8_t MAGIC0 = 0x56, MAGIC1 = 0x46, VERSION = 1;

enum : uint8_t {
  T_DATA = 0x50, T_GAP = 0x51, T_EVENT = 0x52, T_HEARTBEAT = 0x53,
  T_RESPONSE = 0x6F, T_PING = 0x70, T_ECHO = 0x71,
  C_START = 0x60, C_STOP = 0x61, C_ACK = 0x62, C_RESUME = 0x63, C_TARE = 0x64,
  C_LED = 0x65, C_WRITE_DESCRIPTOR = 0x66, C_KEY_SETUP = 0x67,
};

enum Status : uint8_t {
  ST_OK = 0, ST_BAD_CRC = 1, ST_BAD_MAC = 2, ST_REPLAY = 3, ST_BAD_PAYLOAD = 4,
  ST_UNSUPPORTED_RATE = 5, ST_NO_KEY = 6, ST_BUSY = 7, ST_EEPROM_ERROR = 8, ST_UNKNOWN_COMMAND = 9,
};

enum EventKind : uint8_t { EV_KNOCK = 1, EV_FLASH = 2, EV_BUTTON = 3, EV_TARE = 4, EV_START = 5, EV_STOP = 6 };
enum GapReason : uint8_t { GAP_RING_FULL = 1, GAP_SENSOR_TIMEOUT = 2, GAP_RESUME_TOO_OLD = 3 };

constexpr size_t MAX_SAMPLES = 55;      // 23 + 4 x 55 = 243 bytes, one 247-byte MTU notification
constexpr size_t MAX_FRAME = 244;
constexpr size_t MAC_LEN = 16;
constexpr size_t DATA_OVERHEAD = 23;
constexpr size_t GAP_LEN = 23, EVENT_LEN = 23, HEARTBEAT_LEN = 22, RESPONSE_LEN = 9;
constexpr size_t PING_LEN = 18, ECHO_LEN = 34;
constexpr size_t DESCRIPTOR_READ_CHUNK = 232;

uint16_t crc16(const uint8_t *p, size_t n);

// Encoders: write into out (at least MAX_FRAME bytes), return the length.
size_t encode_data(uint8_t *out, uint16_t seq, uint8_t port, uint8_t voie, uint64_t t0_us,
                   uint32_t dt_us, const int32_t *raw, uint8_t n);
size_t encode_gap(uint8_t *out, uint16_t seq, uint8_t port, uint8_t voie, uint64_t t0_us,
                  uint32_t count, uint8_t reason);
size_t encode_event(uint8_t *out, uint16_t seq, uint8_t kind, uint8_t port, uint8_t voie,
                    uint64_t t_us, int32_t value);
size_t encode_heartbeat(uint8_t *out, uint16_t last_seq, uint64_t t_us, uint8_t battery,
                        uint16_t oldest_seq, uint16_t unacked, uint8_t flags);
size_t encode_response(uint8_t *out, uint16_t seq, uint8_t status);
size_t encode_echo(uint8_t *out, uint32_t id, uint64_t t_host_ns, uint64_t t_rx_us, uint64_t t_tx_us);
size_t encode_ping(uint8_t *out, uint32_t id, uint64_t t_host_ns);
// Ping: true when valid.
bool decode_ping(const uint8_t *p, size_t n, uint32_t *id, uint64_t *t_host_ns);

// SHA-256 and HMAC-SHA256 (small, portable).
void sha256(const uint8_t *data, size_t n, uint8_t out[32]);
void hmac_sha256(const uint8_t *key, size_t key_len, const uint8_t *a, size_t a_len,
                 const uint8_t *b, size_t b_len, uint8_t out[32]);

struct ChannelRate { uint8_t port, voie; uint16_t rate_hz; };

struct Command {
  uint8_t type;
  uint16_t seq;
  // START
  uint8_t n_channels;
  ChannelRate channels[16];
  // ACK, RESUME
  uint16_t seq_arg;
  // TARE
  uint8_t port, voie;
  // LED
  uint8_t rgb[3];
  uint16_t flash_ms;
  // WRITE_DESCRIPTOR
  uint16_t offset, total, chunk_len;
  const uint8_t *chunk;  // points into the command bytes
  // KEY_SETUP
  uint8_t key[32];
};

// Verify (CRC, then HMAC with key or, for KEY_SETUP, with the key it carries) and decode.
// key may be null when no key is set: every command but KEY_SETUP then gives ST_NO_KEY.
Status parse_command(const uint8_t *p, size_t n, const uint8_t *key, uint32_t nonce, Command *out);

// Encode a signed command (the host does this; used by the host test).
size_t encode_command(uint8_t *out, uint8_t type, uint16_t seq, const uint8_t *payload, uint16_t len,
                      const uint8_t *key, uint32_t nonce);

// hub_info as a CBOR map with integer keys 0..8 (PROTOCOL.md section 4.5).
size_t encode_hub_info(uint8_t *out, size_t cap, const char *model, const char *serial,
                       const char *firmware, int battery /* -1 = absent */, uint32_t caps,
                       uint32_t ring_frames, uint32_t nonce, bool key_set);

struct PortEntry { uint8_t port, state; uint16_t len, crc; };
enum PortState : uint8_t { PS_EMPTY = 0, PS_EEPROM = 1, PS_BUILTIN = 2, PS_CHIP_MISSING = 3, PS_EEPROM_CORRUPT = 4 };
size_t encode_ports(uint8_t *out, const PortEntry *list, uint8_t n);

// Answer to a read of `descriptor`: port | total u16 | offset u16 | crc u16 | data.
size_t descriptor_read(uint8_t *out, uint8_t port, const uint8_t *desc, uint16_t len, uint16_t offset);

}  // namespace vf
