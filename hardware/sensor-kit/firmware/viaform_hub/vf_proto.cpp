// SPDX-License-Identifier: MIT OR Apache-2.0
#include "vf_proto.h"

#include <string.h>

namespace vf {
namespace {

struct W {
  uint8_t *p;
  size_t n = 0;
  explicit W(uint8_t *out) : p(out) {}
  void u8(uint8_t v) { p[n++] = v; }
  void u16(uint16_t v) { u8(v & 0xFF); u8(v >> 8); }
  void u32(uint32_t v) { for (int i = 0; i < 4; i++) u8((v >> (8 * i)) & 0xFF); }
  void u64(uint64_t v) { for (int i = 0; i < 8; i++) u8((v >> (8 * i)) & 0xFF); }
  void head(uint8_t type) { u8(MAGIC0); u8(MAGIC1); u8(VERSION); u8(type); }
  size_t finish() { u16(crc16(p, n)); return n; }
};

uint16_t rd16(const uint8_t *p) { return (uint16_t)(p[0] | (p[1] << 8)); }
uint32_t rd32(const uint8_t *p) { return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24); }
uint64_t rd64(const uint8_t *p) { return (uint64_t)rd32(p) | ((uint64_t)rd32(p + 4) << 32); }

// ---------------------------------------------------------------- SHA-256

const uint32_t K[64] = {
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2};

inline uint32_t ror(uint32_t x, int r) { return (x >> r) | (x << (32 - r)); }

struct Sha {
  uint32_t h[8] = {0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19};
  uint8_t buf[64];
  size_t used = 0;
  uint64_t total = 0;

  void block(const uint8_t *b) {
    uint32_t w[64];
    for (int i = 0; i < 16; i++) w[i] = ((uint32_t)b[4 * i] << 24) | ((uint32_t)b[4 * i + 1] << 16) | ((uint32_t)b[4 * i + 2] << 8) | b[4 * i + 3];
    for (int i = 16; i < 64; i++) {
      uint32_t s0 = ror(w[i - 15], 7) ^ ror(w[i - 15], 18) ^ (w[i - 15] >> 3);
      uint32_t s1 = ror(w[i - 2], 17) ^ ror(w[i - 2], 19) ^ (w[i - 2] >> 10);
      w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    uint32_t a = h[0], bb = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7];
    for (int i = 0; i < 64; i++) {
      uint32_t t1 = hh + (ror(e, 6) ^ ror(e, 11) ^ ror(e, 25)) + ((e & f) ^ (~e & g)) + K[i] + w[i];
      uint32_t t2 = (ror(a, 2) ^ ror(a, 13) ^ ror(a, 22)) + ((a & bb) ^ (a & c) ^ (bb & c));
      hh = g; g = f; f = e; e = d + t1; d = c; c = bb; bb = a; a = t1 + t2;
    }
    h[0] += a; h[1] += bb; h[2] += c; h[3] += d; h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
  }
  void update(const uint8_t *p, size_t n) {
    total += n;
    while (n > 0) {
      size_t take = 64 - used < n ? 64 - used : n;
      memcpy(buf + used, p, take);
      used += take; p += take; n -= take;
      if (used == 64) { block(buf); used = 0; }
    }
  }
  void final(uint8_t out[32]) {
    uint64_t bits = total * 8;
    uint8_t pad = 0x80;
    update(&pad, 1);
    uint8_t zero = 0;
    while (used != 56) update(&zero, 1);
    uint8_t len[8];
    for (int i = 0; i < 8; i++) len[i] = (uint8_t)(bits >> (56 - 8 * i));
    update(len, 8);
    for (int i = 0; i < 8; i++) {
      out[4 * i] = h[i] >> 24; out[4 * i + 1] = h[i] >> 16; out[4 * i + 2] = h[i] >> 8; out[4 * i + 3] = h[i];
    }
  }
};

// ---------------------------------------------------------------- CBOR writer

struct Cbor {
  uint8_t *p;
  size_t cap, n = 0;
  bool ok = true;
  void put(uint8_t b) { if (n < cap) p[n++] = b; else ok = false; }
  void head(uint8_t major, uint64_t v) {
    uint8_t m = major << 5;
    if (v < 24) put(m | (uint8_t)v);
    else if (v <= 0xFF) { put(m | 24); put((uint8_t)v); }
    else if (v <= 0xFFFF) { put(m | 25); put(v >> 8); put(v & 0xFF); }
    else if (v <= 0xFFFFFFFFull) { put(m | 26); for (int i = 3; i >= 0; i--) put((v >> (8 * i)) & 0xFF); }
    else { put(m | 27); for (int i = 7; i >= 0; i--) put((v >> (8 * i)) & 0xFF); }
  }
  void uint(uint64_t v) { head(0, v); }
  void text(const char *s) { size_t l = strlen(s); head(3, l); for (size_t i = 0; i < l; i++) put((uint8_t)s[i]); }
  void map(size_t n_pairs) { head(5, n_pairs); }
  void boolean(bool b) { put(b ? 0xF5 : 0xF4); }
};

}  // namespace

uint16_t crc16(const uint8_t *p, size_t n) {
  uint16_t crc = 0xFFFF;
  for (size_t i = 0; i < n; i++) {
    crc ^= (uint16_t)p[i] << 8;
    for (int b = 0; b < 8; b++) crc = (crc & 0x8000) ? (uint16_t)((crc << 1) ^ 0x1021) : (uint16_t)(crc << 1);
  }
  return crc;
}

size_t encode_data(uint8_t *out, uint16_t seq, uint8_t port, uint8_t voie, uint64_t t0_us, uint32_t dt_us,
                   const int32_t *raw, uint8_t n) {
  W w(out);
  w.head(T_DATA); w.u16(seq); w.u8(port); w.u8(voie); w.u64(t0_us); w.u32(dt_us); w.u8(n);
  for (uint8_t i = 0; i < n; i++) w.u32((uint32_t)raw[i]);
  return w.finish();
}

size_t encode_gap(uint8_t *out, uint16_t seq, uint8_t port, uint8_t voie, uint64_t t0_us, uint32_t count, uint8_t reason) {
  W w(out);
  w.head(T_GAP); w.u16(seq); w.u8(port); w.u8(voie); w.u64(t0_us); w.u32(count); w.u8(reason);
  return w.finish();
}

size_t encode_event(uint8_t *out, uint16_t seq, uint8_t kind, uint8_t port, uint8_t voie, uint64_t t_us, int32_t value) {
  W w(out);
  w.head(T_EVENT); w.u16(seq); w.u8(kind); w.u8(port); w.u8(voie); w.u64(t_us); w.u32((uint32_t)value);
  return w.finish();
}

size_t encode_heartbeat(uint8_t *out, uint16_t last_seq, uint64_t t_us, uint8_t battery, uint16_t oldest_seq,
                        uint16_t unacked, uint8_t flags) {
  W w(out);
  w.head(T_HEARTBEAT); w.u16(last_seq); w.u64(t_us); w.u8(battery); w.u16(oldest_seq); w.u16(unacked); w.u8(flags);
  return w.finish();
}

size_t encode_response(uint8_t *out, uint16_t seq, uint8_t status) {
  W w(out);
  w.head(T_RESPONSE); w.u16(seq); w.u8(status);
  return w.finish();
}

size_t encode_echo(uint8_t *out, uint32_t id, uint64_t t_host_ns, uint64_t t_rx_us, uint64_t t_tx_us) {
  W w(out);
  w.head(T_ECHO); w.u32(id); w.u64(t_host_ns); w.u64(t_rx_us); w.u64(t_tx_us);
  return w.finish();
}

size_t encode_ping(uint8_t *out, uint32_t id, uint64_t t_host_ns) {
  W w(out);
  w.head(T_PING); w.u32(id); w.u64(t_host_ns);
  return w.finish();
}

bool decode_ping(const uint8_t *p, size_t n, uint32_t *id, uint64_t *t_host_ns) {
  if (n != PING_LEN || p[0] != MAGIC0 || p[1] != MAGIC1 || p[2] != VERSION || p[3] != T_PING) return false;
  if (crc16(p, n - 2) != rd16(p + n - 2)) return false;
  *id = rd32(p + 4);
  *t_host_ns = rd64(p + 8);
  return true;
}

void sha256(const uint8_t *data, size_t n, uint8_t out[32]) {
  Sha s;
  s.update(data, n);
  s.final(out);
}

void hmac_sha256(const uint8_t *key, size_t key_len, const uint8_t *a, size_t a_len, const uint8_t *b,
                 size_t b_len, uint8_t out[32]) {
  uint8_t k[64] = {0};
  if (key_len > 64) sha256(key, key_len, k); else memcpy(k, key, key_len);
  uint8_t ipad[64], opad[64];
  for (int i = 0; i < 64; i++) { ipad[i] = k[i] ^ 0x36; opad[i] = k[i] ^ 0x5c; }
  uint8_t inner[32];
  Sha si; si.update(ipad, 64); si.update(a, a_len); si.update(b, b_len); si.final(inner);
  Sha so; so.update(opad, 64); so.update(inner, 32); so.final(out);
}

static void mac16(const uint8_t *key, uint32_t nonce, const uint8_t *signed_bytes, size_t n, uint8_t out[MAC_LEN]) {
  uint8_t nb[4] = {(uint8_t)nonce, (uint8_t)(nonce >> 8), (uint8_t)(nonce >> 16), (uint8_t)(nonce >> 24)};
  uint8_t full[32];
  hmac_sha256(key, 32, nb, 4, signed_bytes, n, full);
  memcpy(out, full, MAC_LEN);
}

size_t encode_command(uint8_t *out, uint8_t type, uint16_t seq, const uint8_t *payload, uint16_t len,
                      const uint8_t *key, uint32_t nonce) {
  W w(out);
  w.head(type); w.u16(seq); w.u16(len);
  for (uint16_t i = 0; i < len; i++) w.u8(payload[i]);
  uint8_t tag[MAC_LEN];
  mac16(type == C_KEY_SETUP ? payload : key, nonce, out, w.n, tag);
  for (size_t i = 0; i < MAC_LEN; i++) w.u8(tag[i]);
  return w.finish();
}

Status parse_command(const uint8_t *p, size_t n, const uint8_t *key, uint32_t nonce, Command *c) {
  if (n < 8 + MAC_LEN + 2 || p[0] != MAGIC0 || p[1] != MAGIC1 || p[2] != VERSION) return ST_BAD_PAYLOAD;
  uint16_t len = rd16(p + 6);
  if ((size_t)8 + len + MAC_LEN + 2 != n) return ST_BAD_PAYLOAD;
  if (crc16(p, n - 2) != rd16(p + n - 2)) return ST_BAD_CRC;
  uint8_t type = p[3];
  const uint8_t *pl = p + 8;
  const uint8_t *signing = key;
  if (type == C_KEY_SETUP) {
    if (len != 32) return ST_BAD_PAYLOAD;
    signing = pl;
  } else if (key == nullptr) {
    return ST_NO_KEY;
  }
  uint8_t tag[MAC_LEN];
  mac16(signing, nonce, p, 8 + len, tag);
  uint8_t diff = 0;
  for (size_t i = 0; i < MAC_LEN; i++) diff |= tag[i] ^ p[8 + len + i];
  if (diff != 0) return ST_BAD_MAC;
  memset(c, 0, sizeof *c);
  c->type = type;
  c->seq = rd16(p + 4);
  switch (type) {
    case C_START: {
      if (len < 1) return ST_BAD_PAYLOAD;
      uint8_t k = pl[0];
      if (len != 1 + 4 * k || k > 16) return ST_BAD_PAYLOAD;
      c->n_channels = k;
      for (uint8_t i = 0; i < k; i++) {
        c->channels[i].port = pl[1 + 4 * i];
        c->channels[i].voie = pl[2 + 4 * i];
        c->channels[i].rate_hz = rd16(pl + 3 + 4 * i);
      }
      return ST_OK;
    }
    case C_STOP: return len == 0 ? ST_OK : ST_BAD_PAYLOAD;
    case C_ACK:
    case C_RESUME:
      if (len != 2) return ST_BAD_PAYLOAD;
      c->seq_arg = rd16(pl);
      return ST_OK;
    case C_TARE:
      if (len != 2) return ST_BAD_PAYLOAD;
      c->port = pl[0]; c->voie = pl[1];
      return ST_OK;
    case C_LED:
      if (len != 5) return ST_BAD_PAYLOAD;
      memcpy(c->rgb, pl, 3);
      c->flash_ms = rd16(pl + 3);
      return ST_OK;
    case C_WRITE_DESCRIPTOR:
      if (len < 5) return ST_BAD_PAYLOAD;
      c->port = pl[0];
      c->offset = rd16(pl + 1);
      c->total = rd16(pl + 3);
      c->chunk_len = len - 5;
      c->chunk = pl + 5;
      if ((uint32_t)c->offset + c->chunk_len > c->total) return ST_BAD_PAYLOAD;
      return ST_OK;
    case C_KEY_SETUP:
      memcpy(c->key, pl, 32);
      return ST_OK;
    default:
      return ST_UNKNOWN_COMMAND;
  }
}

size_t encode_hub_info(uint8_t *out, size_t cap, const char *model, const char *serial, const char *firmware,
                       int battery, uint32_t caps, uint32_t ring_frames, uint32_t nonce, bool key_set) {
  Cbor c{out, cap};
  c.map(battery >= 0 ? 9 : 8);
  c.uint(0); c.uint(VERSION);
  c.uint(1); c.text(model);
  c.uint(2); c.text(serial);
  c.uint(3); c.text(firmware);
  if (battery >= 0) { c.uint(4); c.uint((uint64_t)battery); }
  c.uint(5); c.uint(caps);
  c.uint(6); c.uint(ring_frames);
  c.uint(7); c.uint(nonce);
  c.uint(8); c.boolean(key_set);
  return c.ok ? c.n : 0;
}

size_t encode_ports(uint8_t *out, const PortEntry *list, uint8_t n) {
  size_t k = 0;
  out[k++] = n;
  for (uint8_t i = 0; i < n; i++) {
    out[k++] = list[i].port;
    out[k++] = list[i].state;
    out[k++] = list[i].len & 0xFF; out[k++] = list[i].len >> 8;
    out[k++] = list[i].crc & 0xFF; out[k++] = list[i].crc >> 8;
  }
  return k;
}

size_t descriptor_read(uint8_t *out, uint8_t port, const uint8_t *desc, uint16_t len, uint16_t offset) {
  uint16_t start = offset < len ? offset : len;
  uint16_t end = (uint16_t)(start + DESCRIPTOR_READ_CHUNK < len ? start + DESCRIPTOR_READ_CHUNK : len);
  uint16_t crc = crc16(desc, len);
  size_t k = 0;
  out[k++] = port;
  out[k++] = len & 0xFF; out[k++] = len >> 8;
  out[k++] = start & 0xFF; out[k++] = start >> 8;
  out[k++] = crc & 0xFF; out[k++] = crc >> 8;
  memcpy(out + k, desc + start, end - start);
  return k + (end - start);
}

}  // namespace vf
