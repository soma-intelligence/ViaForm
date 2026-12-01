// Host test of the firmware protocol code against the reference vectors of probe/src/golden.rs.
//   c++ -std=c++17 -DVF_HOST_TEST -I../viaform_hub proto_test.cpp ../viaform_hub/vf_proto.cpp ../viaform_hub/vf_ring.cpp -o /tmp/vf_proto_test && /tmp/vf_proto_test
// SPDX-License-Identifier: MIT OR Apache-2.0
#include <stdio.h>
#include <string.h>

#include <vector>

#include "vf_proto.h"
#include "vf_ring.h"
#include "vf_tables.h"

static int failures = 0, checks = 0;

static void same(const char *what, const uint8_t *a, size_t an, const uint8_t *b, size_t bn) {
  checks++;
  if (an == bn && memcmp(a, b, an) == 0) return;
  failures++;
  printf("FAIL %s (%zu vs %zu bytes)\n", what, an, bn);
}

static void expect(const char *what, bool ok) {
  checks++;
  if (!ok) { failures++; printf("FAIL %s\n", what); }
}

#define SAME(what, buf, n, golden) same(what, buf, n, golden, sizeof golden)

int main() {
  uint8_t b[256];
  size_t n;
  int32_t raw[4] = {100, -100, 8388607, -8388608};
  n = vf::encode_data(b, 0x0102, 1, 0, 1000000, 12500, raw, 4);
  SAME("data", b, n, GOLDEN_DATA);
  n = vf::encode_gap(b, 0x0200, 0xFF, 0xFF, 0, 12, vf::GAP_RESUME_TOO_OLD);
  SAME("gap", b, n, GOLDEN_GAP);
  n = vf::encode_event(b, 7, vf::EV_KNOCK, 0, 0, 5123456, 0);
  SAME("event", b, n, GOLDEN_EVENT);
  n = vf::encode_heartbeat(b, 7, 6000000, 255, 0, 3, 0x05);
  SAME("heartbeat", b, n, GOLDEN_HEARTBEAT);
  n = vf::encode_ping(b, 1, 1000000000ull);
  SAME("ping", b, n, GOLDEN_PING);
  n = vf::encode_echo(b, 1, 1000000000ull, 4200000, 4200150);
  SAME("echo", b, n, GOLDEN_ECHO);
  n = vf::encode_response(b, 1, vf::ST_OK);
  SAME("response", b, n, GOLDEN_RESPONSE);

  uint32_t id; uint64_t th;
  expect("ping decodes", vf::decode_ping(GOLDEN_PING, sizeof GOLDEN_PING, &id, &th) && id == 1 && th == 1000000000ull);

  // Commands: the firmware's encoder matches the host's, and the parser accepts them.
  uint8_t start_pl[] = {2, 1, 0, 80, 0, 3, 0, 80, 0};
  n = vf::encode_command(b, vf::C_START, 1, start_pl, sizeof start_pl, GOLDEN_KEY, GOLDEN_NONCE);
  SAME("cmd_start", b, n, GOLDEN_CMD_START);
  uint8_t ack_pl[] = {0x10, 0x00};
  n = vf::encode_command(b, vf::C_ACK, 2, ack_pl, 2, GOLDEN_KEY, GOLDEN_NONCE);
  SAME("cmd_ack", b, n, GOLDEN_CMD_ACK);
  vf::Command c;
  expect("start parses", vf::parse_command(GOLDEN_CMD_START, sizeof GOLDEN_CMD_START, GOLDEN_KEY, GOLDEN_NONCE, &c) == vf::ST_OK &&
                             c.type == vf::C_START && c.n_channels == 2 && c.channels[1].port == 3 && c.channels[1].rate_hz == 80);
  expect("ack parses", vf::parse_command(GOLDEN_CMD_ACK, sizeof GOLDEN_CMD_ACK, GOLDEN_KEY, GOLDEN_NONCE, &c) == vf::ST_OK && c.seq_arg == 0x10 && c.seq == 2);
  expect("wrong nonce refused", vf::parse_command(GOLDEN_CMD_ACK, sizeof GOLDEN_CMD_ACK, GOLDEN_KEY, GOLDEN_NONCE + 1, &c) == vf::ST_BAD_MAC);
  expect("no key refused", vf::parse_command(GOLDEN_CMD_ACK, sizeof GOLDEN_CMD_ACK, nullptr, GOLDEN_NONCE, &c) == vf::ST_NO_KEY);
  uint8_t bad[sizeof GOLDEN_CMD_ACK];
  memcpy(bad, GOLDEN_CMD_ACK, sizeof bad);
  bad[8] ^= 1;
  expect("crc refused", vf::parse_command(bad, sizeof bad, GOLDEN_KEY, GOLDEN_NONCE, &c) == vf::ST_BAD_CRC);

  // SHA-256 of "abc".
  uint8_t h[32];
  vf::sha256((const uint8_t *)"abc", 3, h);
  const uint8_t abc[4] = {0xba, 0x78, 0x16, 0xbf};
  expect("sha256 abc", memcmp(h, abc, 4) == 0);

  n = vf::encode_hub_info(b, sizeof b, "VF-HUB-1-E1", "7F3A", "0.1.0", -1, 0x1A, 32768, GOLDEN_NONCE, true);
  SAME("hub_info", b, n, GOLDEN_HUB_INFO);
  vf::PortEntry ports[2] = {{0, vf::PS_BUILTIN, 0x0150, 0xBEEF}, {1, vf::PS_EEPROM, 0x0200, 0x1234}};
  n = vf::encode_ports(b, ports, 2);
  SAME("ports", b, n, GOLDEN_PORTS);

  // Descriptor read answers walk the whole descriptor.
  std::vector<uint8_t> got;
  uint16_t off = 0;
  while (off < VF_DESC_LEN[1]) {
    n = vf::descriptor_read(b, 1, VF_DESC[1], VF_DESC_LEN[1], off);
    got.insert(got.end(), b + 7, b + n);
    off = (uint16_t)got.size();
  }
  same("descriptor read", got.data(), got.size(), VF_DESC[1], VF_DESC_LEN[1]);
  expect("serial placeholder", memcmp(VF_DESC[1] + VF_DESC_SERIAL_AT[1], "ZZZZ", 4) == 0);

  // Ring: overwrite, overflow flag, unwrap across 65536.
  static uint8_t slots[8 * vf::MAX_FRAME], lens[8];
  vf::Ring r;
  r.init(slots, lens, 8);
  uint8_t f[vf::MAX_FRAME];
  for (int i = 0; i < 6; i++) { f[0] = (uint8_t)i; r.push(f, 30); }
  r.ack(3);
  for (int i = 6; i < 12; i++) { f[0] = (uint8_t)i; r.push(f, 30); }
  size_t len = 0;
  expect("oldest kept", r.oldest() == 4 && r.get(4, &len) && r.get(4, &len)[0] == 4 && len == 30);
  expect("overwritten gone", r.get(3, &len) == nullptr);
  expect("no overflow past ack", !r.overflowed());
  for (int i = 0; i < 3; i++) r.push(f, 30);
  expect("overflow of unacked", r.overflowed());
  expect("unwrap", r.unwrap(14) == 14 && r.unwrap(0) == 0);

  printf("%d checks, %d failures\n", checks, failures);
  return failures == 0 ? 0 : 1;
}
