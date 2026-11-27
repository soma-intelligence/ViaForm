// ViaForm K1 hub, E1 prototype: XIAO ESP32-S3 + ADS1220 + 2 x MAX31856 + INA228 + BME280.
// Implements probe/PROTOCOL.md (GATT service, frames, ring + resume, signed commands, clock).
// Board: esp32:esp32:XIAO_ESP32S3 with PSRAM=opi. See ../../README.md for wiring and build.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include <BLEDevice.h>
#include <BLESecurity.h>
#include <BLEServer.h>
#include <Preferences.h>
#include <esp_mac.h>
#include <esp_random.h>
#include <esp_timer.h>

#include "vf_proto.h"
#include "vf_ring.h"
#include "vf_sensors.h"
#include "vf_tables.h"

namespace {

constexpr const char *MODEL = "VF-HUB-1-E1";
constexpr const char *FIRMWARE = "0.1.0";
constexpr uint32_t TICK_US = 6250;  // 160 Hz on the hub crystal
constexpr uint16_t TICK_HZ = 160;
constexpr uint32_t CAPS = (1u << 3) | (1u << 4);  // BME280, knock input (+ PSRAM when found)
constexpr uint16_t DESC_CAP = 2048;
constexpr uint32_t PAIRING_PASSKEY_DEFAULT = 0;  // 0 = random 6 digits shown on the console
constexpr uint32_t SETUP_WINDOW_MS = 120000;     // key setup accepted this long after a BOOT-held reset

// ------------------------------------------------------------------ state

SemaphoreHandle_t g_lock;
vf::Ring g_ring;
char g_serial[5] = "0000";
uint32_t g_caps = CAPS;

uint8_t g_key[32];
bool g_key_set = false;
bool g_setup_open = false;
uint32_t g_setup_until_ms = 0;
Preferences g_prefs;

// Descriptors served per port.
uint8_t g_desc[4][DESC_CAP];
uint16_t g_desc_len[4];
uint8_t g_port_state[4];
uint8_t g_desc_read_port = 0;
uint16_t g_desc_read_offset = 0;
// Chunked WRITE_DESCRIPTOR assembly.
uint8_t g_wbuf[DESC_CAP];
uint16_t g_wlen = 0;
int g_wport = -1;

// Link.
BLEServer *g_server;
BLECharacteristic *g_hub_info, *g_ports, *g_descriptor, *g_control, *g_stream, *g_clock;
volatile bool g_connected = false;
uint32_t g_nonce = 0;
bool g_has_cmd_seq = false;
uint16_t g_last_cmd_seq = 0;
uint32_t g_send_from = 0;
bool g_resume_gap = false;  // an unsequenced ResumeTooOld gap waits
uint32_t g_resume_gap_from = 0, g_resume_gap_count = 0;
uint32_t g_next_heartbeat_ms = 0;
int g_conn_params_tries = 3;  // 3 = done or given up

// Streaming.
struct Active {
  uint8_t port, voie;
  uint32_t every, phase;
  uint8_t per_frame;
  int32_t pending[vf::MAX_SAMPLES];
  uint8_t n;
  uint64_t t0_us;
  uint32_t lost;  // samples skipped since the last good one
  uint64_t lost_t0_us;
};
Active g_active[16];
uint8_t g_n_active = 0;
volatile bool g_streaming = false;
uint64_t g_tick_base_us = 0;
uint64_t g_tick = 0;
TaskHandle_t g_sampler;
esp_timer_handle_t g_timer;
volatile uint64_t g_knock_us = 0;
volatile bool g_knock = false;
uint32_t g_led_off_ms = 0;
bool g_led_on = false;

struct ChannelInfo { uint8_t port, voie; uint16_t max_rate_hz; };
// Same limits as the nominal descriptors (probe/src/kit.rs).
const ChannelInfo CHANNELS[] = {
    {0, 0, 1}, {0, 1, 1}, {0, 2, 1},  // BME280: T, p, RH
    {1, 0, 80}, {1, 1, 80},           // ADS1220: load cell, quarter bridge
    {2, 0, 10}, {2, 1, 10},           // MAX31856 x 2
    {3, 0, 160}, {3, 1, 160},         // INA228: shunt, bus
};

uint64_t tick_us(uint64_t k) { return g_tick_base_us + k * TICK_US; }

// ------------------------------------------------------------------ ring (lock held by callers)

void push_frame(const uint8_t *f, size_t n) { g_ring.push(f, n); }

void push_event(uint8_t kind, uint8_t port, uint8_t voie, uint64_t t_us, int32_t value) {
  uint8_t f[vf::MAX_FRAME];
  size_t n = vf::encode_event(f, (uint16_t)g_ring.next(), kind, port, voie, t_us, value);
  push_frame(f, n);
}

void flush(Active &a) {
  if (a.n == 0) return;
  uint8_t f[vf::MAX_FRAME];
  size_t n = vf::encode_data(f, (uint16_t)g_ring.next(), a.port, a.voie, a.t0_us, a.every * TICK_US, a.pending, a.n);
  push_frame(f, n);
  a.n = 0;
}

void flush_lost(Active &a) {
  if (a.lost == 0) return;
  uint8_t f[vf::MAX_FRAME];
  size_t n = vf::encode_gap(f, (uint16_t)g_ring.next(), a.port, a.voie, a.lost_t0_us, a.lost, vf::GAP_SENSOR_TIMEOUT);
  push_frame(f, n);
  a.lost = 0;
}

// ------------------------------------------------------------------ descriptors

void load_descriptors() {
  for (uint8_t p = 0; p < 4; p++) {
    int n = vf_hw::eeprom_read_descriptor(p, g_desc[p], DESC_CAP);
    if (n > 0) {
      g_desc_len[p] = (uint16_t)n;
      g_port_state[p] = vf::PS_EEPROM;
      continue;
    }
    bool chip = (p == 0 && vf_hw::bme_present()) || (p == 1 && vf_hw::ads_present()) ||
                (p == 2 && (vf_hw::tc_present(0) || vf_hw::tc_present(1))) || (p == 3 && vf_hw::ina_present());
    if (n < 0 && vf_hw::eeprom_present(p)) {
      g_port_state[p] = vf::PS_EEPROM_CORRUPT;
      g_desc_len[p] = 0;
    } else if (!chip) {
      g_port_state[p] = vf::PS_CHIP_MISSING;
      g_desc_len[p] = 0;
    } else {
      // Nominal descriptor, the 4 placeholder digits replaced by the hub serial.
      memcpy(g_desc[p], VF_DESC[p], VF_DESC_LEN[p]);
      memcpy(g_desc[p] + VF_DESC_SERIAL_AT[p], g_serial, 4);
      g_desc_len[p] = VF_DESC_LEN[p];
      g_port_state[p] = vf::PS_BUILTIN;
    }
  }
}

void refresh_ports() {
  vf::PortEntry list[4];
  for (uint8_t p = 0; p < 4; p++) {
    list[p] = {p, g_port_state[p], g_desc_len[p], g_desc_len[p] ? vf::crc16(g_desc[p], g_desc_len[p]) : (uint16_t)0};
  }
  uint8_t out[1 + 4 * 6];
  size_t n = vf::encode_ports(out, list, 4);
  g_ports->setValue(out, n);
}

void refresh_hub_info() {
  uint8_t out[128];
  size_t n = vf::encode_hub_info(out, sizeof out, MODEL, g_serial, FIRMWARE, -1, g_caps, g_ring.capacity(), g_nonce,
                                 g_key_set);
  g_hub_info->setValue(out, n);
}

void refresh_descriptor_read() {
  uint8_t out[7 + vf::DESCRIPTOR_READ_CHUNK];
  uint8_t p = g_desc_read_port < 4 ? g_desc_read_port : 0;
  size_t n = vf::descriptor_read(out, p, g_desc[p], g_desc_len[p], g_desc_read_offset);
  g_descriptor->setValue(out, n);
}

// ------------------------------------------------------------------ commands

const ChannelInfo *channel(uint8_t port, uint8_t voie) {
  for (const ChannelInfo &c : CHANNELS)
    if (c.port == port && c.voie == voie) return &c;
  return nullptr;
}

vf::Status start(const vf::Command &c) {
  Active next[16];
  uint8_t k = 0;
  for (uint8_t i = 0; i < c.n_channels; i++) {
    const vf::ChannelRate &r = c.channels[i];
    if (r.rate_hz == 0) continue;
    const ChannelInfo *ch = channel(r.port, r.voie);
    if (ch == nullptr || g_port_state[r.port] == vf::PS_CHIP_MISSING) return vf::ST_BAD_PAYLOAD;
    if (r.rate_hz > ch->max_rate_hz || TICK_HZ % r.rate_hz != 0) return vf::ST_UNSUPPORTED_RATE;
    Active &a = next[k++];
    memset(&a, 0, sizeof a);
    a.port = r.port;
    a.voie = r.voie;
    a.every = TICK_HZ / r.rate_hz;
    a.phase = r.voie % a.every;  // the ADS1220 alternates its inputs
    uint16_t pf = r.rate_hz / 10;
    a.per_frame = (uint8_t)(pf < 1 ? 1 : (pf > vf::MAX_SAMPLES ? vf::MAX_SAMPLES : pf));
  }
  memcpy(g_active, next, sizeof(Active) * k);
  g_n_active = k;
  g_ring.reset();
  g_send_from = 0;
  g_resume_gap = false;
  g_streaming = true;
  push_event(vf::EV_START, 0, 0, tick_us(g_tick), 0);
  return vf::ST_OK;
}

vf::Status apply(const vf::Command &c) {
  if (!g_key_set && c.type != vf::C_KEY_SETUP) return vf::ST_NO_KEY;
  switch (c.type) {
    case vf::C_KEY_SETUP:
      if (g_key_set || !g_setup_open || millis() > g_setup_until_ms) return vf::ST_BUSY;
      memcpy(g_key, c.key, 32);
      g_key_set = true;
      g_setup_open = false;
      g_prefs.putBytes("key", g_key, 32);
      return vf::ST_OK;
    case vf::C_START:
      return start(c);
    case vf::C_STOP:
      for (uint8_t i = 0; i < g_n_active; i++) {
        flush_lost(g_active[i]);
        flush(g_active[i]);
      }
      push_event(vf::EV_STOP, 0, 0, tick_us(g_tick), 0);
      g_streaming = false;
      g_n_active = 0;
      return vf::ST_OK;
    case vf::C_ACK:
      g_ring.ack(g_ring.unwrap(c.seq_arg));
      return vf::ST_OK;
    case vf::C_RESUME: {
      uint32_t from = g_ring.unwrap(c.seq_arg) + 1;
      uint32_t oldest = g_ring.oldest();
      if (from < oldest) {
        g_resume_gap = true;  // ResumeTooOld: unsequenced, seq = first lost frame
        g_resume_gap_from = from;
        g_resume_gap_count = oldest - from;
        g_send_from = oldest;
      } else {
        g_resume_gap = false;
        g_send_from = from < g_ring.next() ? from : g_ring.next();
      }
      return vf::ST_OK;
    }
    case vf::C_TARE:
      push_event(vf::EV_TARE, c.port, c.voie, tick_us(g_tick), 0);
      return vf::ST_OK;
    case vf::C_LED:
      if (c.flash_ms > 0) {
        digitalWrite(vf_hw::PIN_LED, LOW);
        uint64_t t = (uint64_t)esp_timer_get_time();
        g_led_on = true;
        g_led_off_ms = millis() + c.flash_ms;
        push_event(vf::EV_FLASH, 0, 0, t, c.flash_ms);
      } else {
        bool on = c.rgb[0] | c.rgb[1] | c.rgb[2];
        digitalWrite(vf_hw::PIN_LED, on ? LOW : HIGH);
      }
      return vf::ST_OK;
    case vf::C_WRITE_DESCRIPTOR: {
      if (c.port >= 4 || c.total > DESC_CAP) return vf::ST_BAD_PAYLOAD;
      if (c.offset == 0) {
        g_wport = c.port;
        g_wlen = 0;
      }
      if (g_wport != c.port || c.offset != g_wlen) return vf::ST_BAD_PAYLOAD;
      memcpy(g_wbuf + g_wlen, c.chunk, c.chunk_len);
      g_wlen += c.chunk_len;
      if (g_wlen < c.total) return vf::ST_OK;
      g_wport = -1;
      // Minimal check: a CBOR map with the 7 probe keys (the host checks the content).
      if (g_wlen < 2 || g_wbuf[0] != 0xA7) return vf::ST_BAD_PAYLOAD;
      if (!vf_hw::eeprom_write_descriptor(c.port, g_wbuf, g_wlen)) return vf::ST_EEPROM_ERROR;
      memcpy(g_desc[c.port], g_wbuf, g_wlen);
      g_desc_len[c.port] = g_wlen;
      g_port_state[c.port] = vf::PS_EEPROM;
      refresh_ports();
      return vf::ST_OK;
    }
    default:
      return vf::ST_UNKNOWN_COMMAND;
  }
}

void on_control(const uint8_t *p, size_t n) {
  uint16_t seq_hint = n >= 6 ? (uint16_t)(p[4] | (p[5] << 8)) : 0;
  vf::Command c;
  vf::Status st;
  xSemaphoreTake(g_lock, portMAX_DELAY);
  st = vf::parse_command(p, n, g_key_set ? g_key : nullptr, g_nonce, &c);
  if (st == vf::ST_OK) {
    if (g_has_cmd_seq && (uint16_t)(c.seq - g_last_cmd_seq - 1) >= 0x8000) {
      st = vf::ST_REPLAY;  // not after the last accepted one (modulo 2^16)
    } else {
      st = apply(c);
      if (st == vf::ST_OK) {
        g_has_cmd_seq = true;
        g_last_cmd_seq = c.seq;
      }
    }
  }
  xSemaphoreGive(g_lock);
  uint8_t r[vf::RESPONSE_LEN];
  size_t rn = vf::encode_response(r, seq_hint, st);
  g_control->setValue(r, rn);
  g_control->indicate();
}

// ------------------------------------------------------------------ BLE callbacks

class ServerCb : public BLEServerCallbacks {
  void onConnect(BLEServer *s) override {
    xSemaphoreTake(g_lock, portMAX_DELAY);
    g_connected = true;
    g_nonce = esp_random();
    g_has_cmd_seq = false;
    refresh_hub_info();
    xSemaphoreGive(g_lock);
    g_conn_params_tries = 0;  // loop() asks for the connection parameters
  }
  void onDisconnect(BLEServer *s) override {
    xSemaphoreTake(g_lock, portMAX_DELAY);
    g_connected = false;
    // Notifications of the last connection event may be lost: resend after the last ACK.
    g_send_from = g_ring.has_ack() ? g_ring.acked() + 1 : g_ring.oldest();
    g_resume_gap = false;
    xSemaphoreGive(g_lock);
    s->startAdvertising();
  }
};

class ControlCb : public BLECharacteristicCallbacks {
  void onWrite(BLECharacteristic *c) override {
    String v = c->getValue();
    on_control((const uint8_t *)v.c_str(), v.length());
  }
};

class DescriptorCb : public BLECharacteristicCallbacks {
  void onWrite(BLECharacteristic *c) override {
    String v = c->getValue();
    if (v.length() != 3) return;
    const uint8_t *p = (const uint8_t *)v.c_str();
    xSemaphoreTake(g_lock, portMAX_DELAY);
    g_desc_read_port = p[0];
    g_desc_read_offset = (uint16_t)(p[1] | (p[2] << 8));
    refresh_descriptor_read();
    xSemaphoreGive(g_lock);
  }
};

class ClockCb : public BLECharacteristicCallbacks {
  void onWrite(BLECharacteristic *c) override {
    uint64_t t_rx = (uint64_t)esp_timer_get_time();
    String v = c->getValue();
    uint32_t id;
    uint64_t t_host;
    if (!vf::decode_ping((const uint8_t *)v.c_str(), v.length(), &id, &t_host)) return;
    uint8_t e[vf::ECHO_LEN];
    uint64_t t_tx = (uint64_t)esp_timer_get_time();
    size_t n = vf::encode_echo(e, id, t_host, t_rx, t_tx);
    c->setValue(e, n);
    c->notify();
  }
};

void start_ble() {
  BLEDevice::init(String("ViaForm ") + g_serial);
  BLEDevice::setMTU(247);
  BLESecurity *sec = new BLESecurity();
  uint32_t passkey = g_prefs.getUInt("passkey", PAIRING_PASSKEY_DEFAULT);
  if (passkey == 0) {
    passkey = 100000 + esp_random() % 900000;
    g_prefs.putUInt("passkey", passkey);
  }
  sec->setPassKey(true, passkey);
  sec->setCapability(ESP_IO_CAP_OUT);
  sec->setAuthenticationMode(true, true, true);  // bonding, MITM, LE secure connections
  Serial.printf("pairing passkey: %06lu\n", (unsigned long)passkey);

  g_server = BLEDevice::createServer();
  g_server->setCallbacks(new ServerCb());
  BLEService *svc = g_server->createService(BLEUUID(VF_UUID_SERVICE), 30);
  using C = BLECharacteristic;
  g_hub_info = svc->createCharacteristic(VF_UUID_HUB_INFO, C::PROPERTY_READ);
  g_ports = svc->createCharacteristic(VF_UUID_PORTS, C::PROPERTY_READ);
  g_descriptor = svc->createCharacteristic(VF_UUID_DESCRIPTOR, C::PROPERTY_READ | C::PROPERTY_WRITE);
  g_control = svc->createCharacteristic(VF_UUID_CONTROL, C::PROPERTY_WRITE | C::PROPERTY_WRITE_ENC | C::PROPERTY_INDICATE);
  g_stream = svc->createCharacteristic(VF_UUID_STREAM, C::PROPERTY_NOTIFY);
  g_clock = svc->createCharacteristic(VF_UUID_CLOCK, C::PROPERTY_WRITE_NR | C::PROPERTY_NOTIFY);
#if defined(CONFIG_BLUEDROID_ENABLED)
  g_control->setAccessPermissions(ESP_GATT_PERM_READ | ESP_GATT_PERM_WRITE_ENC_MITM);
#endif
  g_control->setCallbacks(new ControlCb());
  g_descriptor->setCallbacks(new DescriptorCb());
  g_clock->setCallbacks(new ClockCb());
  refresh_hub_info();
  refresh_ports();
  refresh_descriptor_read();
  svc->start();
  BLEAdvertising *adv = BLEDevice::getAdvertising();
  adv->addServiceUUID(VF_UUID_SERVICE);
  adv->setScanResponse(true);
  BLEDevice::startAdvertising();
}

// ------------------------------------------------------------------ sampling

void IRAM_ATTR on_knock() {
  if (!g_knock) {
    g_knock_us = (uint64_t)esp_timer_get_time();
    g_knock = true;
  }
}

// esp_timer callbacks run in the esp_timer task (not an ISR).
void on_tick(void *) { xTaskNotifyGive(g_sampler); }

bool read_channel(uint8_t port, uint8_t voie, int32_t *raw, int32_t bme[3], bool *bme_done) {
  switch (port) {
    case 0:
      if (!*bme_done) {
        if (!vf_hw::bme_read(bme)) return false;
        *bme_done = true;
      }
      *raw = bme[voie];
      return true;
    case 1:
      vf_hw::ads_start(voie);
      return vf_hw::ads_read(raw);
    case 2:
      return vf_hw::tc_read(voie, raw);
    case 3:
      return vf_hw::ina_read(voie, raw);
  }
  return false;
}

void sampler_task(void *) {
  for (;;) {
    ulTaskNotifyTake(pdFALSE, portMAX_DELAY);  // one tick per notification, late ticks catch up
    xSemaphoreTake(g_lock, portMAX_DELAY);
    uint64_t k = g_tick;
    uint64_t t = tick_us(k);
    digitalWrite(vf_hw::PIN_SYNC, (k & 1) ? LOW : HIGH);
    if (g_knock) {
      if (g_streaming) push_event(vf::EV_KNOCK, 0, 0, g_knock_us, 0);
      g_knock = false;
    }
    if (g_streaming) {
      int32_t bme[3];
      bool bme_done = false;
      for (uint8_t i = 0; i < g_n_active; i++) {
        Active &a = g_active[i];
        if (k % a.every != a.phase) continue;
        int32_t raw;
        if (!read_channel(a.port, a.voie, &raw, bme, &bme_done)) {
          // Skipped sample: close the open frame, count the hole.
          flush(a);
          if (a.lost == 0) a.lost_t0_us = t;
          a.lost++;
          continue;
        }
        flush_lost(a);
        if (a.n == 0) a.t0_us = t;
        a.pending[a.n++] = raw;
        if (a.n >= a.per_frame) flush(a);
      }
    }
    g_tick = k + 1;
    xSemaphoreGive(g_lock);
  }
}

// ------------------------------------------------------------------ sending

void send_some() {
  if (!g_connected) return;
  uint8_t f[vf::MAX_FRAME];
  for (int i = 0; i < 6; i++) {
    size_t n = 0;
    xSemaphoreTake(g_lock, portMAX_DELAY);
    if (g_resume_gap) {
      n = vf::encode_gap(f, (uint16_t)g_resume_gap_from, 0xFF, 0xFF, 0, g_resume_gap_count, vf::GAP_RESUME_TOO_OLD);
      g_resume_gap = false;
    } else if (millis() >= g_next_heartbeat_ms && g_ring.next() > 0) {
      g_next_heartbeat_ms = millis() + 1000;
      uint32_t last = g_send_from > 0 ? g_send_from - 1 : 0;
      uint8_t flags = (g_streaming ? 1 : 0) | (g_key_set ? 4 : 0) | (g_ring.overflowed() ? 8 : 0);
      uint32_t un = g_ring.unacked();
      n = vf::encode_heartbeat(f, (uint16_t)last, (uint64_t)esp_timer_get_time(), 255, (uint16_t)g_ring.oldest(),
                               (uint16_t)(un > 65535 ? 65535 : un), flags);
    } else {
      if (g_send_from < g_ring.oldest()) g_send_from = g_ring.oldest();
      if (g_send_from < g_ring.next()) {
        const uint8_t *src = g_ring.get(g_send_from, &n);
        if (src != nullptr) memcpy(f, src, n);
        g_send_from++;
      }
    }
    xSemaphoreGive(g_lock);
    if (n == 0) return;
    g_stream->setValue(f, n);
    g_stream->notify();
  }
}

// ------------------------------------------------------------------ console

void console() {
  static String line;
  while (Serial.available()) {
    char ch = (char)Serial.read();
    if (ch != '\n' && ch != '\r') {
      if (line.length() < 64) line += ch;
      continue;
    }
    line.trim();
    if (line.length() == 0) continue;
    xSemaphoreTake(g_lock, portMAX_DELAY);
    if (line == "status") {
      Serial.printf("serial %s fw %s key %s conn %d stream %d ring %lu/%lu next %lu acked %ld over %d\n", g_serial,
                    FIRMWARE, g_key_set ? "set" : "none", g_connected, g_streaming, (unsigned long)(g_ring.next() - g_ring.oldest()),
                    (unsigned long)g_ring.capacity(), (unsigned long)g_ring.next(),
                    g_ring.has_ack() ? (long)g_ring.acked() : -1L, g_ring.overflowed());
      for (uint8_t p = 0; p < 4; p++) Serial.printf("port %u state %u len %u\n", p, g_port_state[p], g_desc_len[p]);
    } else if (line.startsWith("provision ")) {
      // Write the nominal descriptor of a port into its EEPROM (factory step).
      uint8_t p = (uint8_t)line.substring(10).toInt();
      if (p >= 1 && p < 4) {
        uint8_t buf[DESC_CAP];
        memcpy(buf, VF_DESC[p], VF_DESC_LEN[p]);
        memcpy(buf + VF_DESC_SERIAL_AT[p], g_serial, 4);
        bool ok = vf_hw::eeprom_write_descriptor(p, buf, VF_DESC_LEN[p]);
        Serial.printf("provision %u: %s\n", p, ok ? "ok" : "eeprom error");
        load_descriptors();
        refresh_ports();
      } else {
        Serial.println("provision <1..3>");
      }
    } else if (line.startsWith("erase ")) {
      uint8_t p = (uint8_t)line.substring(6).toInt();
      bool ok = p < 4 && vf_hw::eeprom_erase(p);
      Serial.printf("erase %u: %s\n", p, ok ? "ok" : "error");
      load_descriptors();
      refresh_ports();
    } else if (line == "key-reset") {
      // Physical access only (USB console): forget the key; a new KEY_SETUP needs the BOOT window.
      g_prefs.remove("key");
      g_key_set = false;
      Serial.println("key cleared; hold BOOT at reset to open the setup window");
    } else {
      Serial.println("commands: status | provision <port> | erase <port> | key-reset");
    }
    xSemaphoreGive(g_lock);
    line = "";
  }
}

}  // namespace

void setup() {
  Serial.begin(115200);
  g_lock = xSemaphoreCreateMutex();
  pinMode(vf_hw::PIN_LED, OUTPUT);
  digitalWrite(vf_hw::PIN_LED, HIGH);
  pinMode(vf_hw::PIN_SYNC, OUTPUT);
  pinMode(vf_hw::PIN_BOOT, INPUT_PULLUP);
  pinMode(vf_hw::PIN_KNOCK, INPUT);

  uint8_t mac[6];
  esp_read_mac(mac, ESP_MAC_BT);
  snprintf(g_serial, sizeof g_serial, "%02X%02X", mac[4], mac[5]);

  g_prefs.begin("viaform", false);
  g_key_set = g_prefs.getBytes("key", g_key, 32) == 32;
  if (digitalRead(vf_hw::PIN_BOOT) == LOW) {
    g_setup_open = true;
    g_setup_until_ms = millis() + SETUP_WINDOW_MS;
    Serial.println("key setup window open for 120 s");
  }

  // Ring: in PSRAM when present (16384 frames, about 4 MB), else a small one in RAM.
  uint32_t cap = 512;
  uint8_t *slots = nullptr, *lens = nullptr;
  if (psramFound()) {
    cap = 16384;
    slots = (uint8_t *)ps_malloc((size_t)cap * vf::MAX_FRAME);
    lens = (uint8_t *)ps_malloc(cap);
    g_caps |= 1u << 1;
  }
  if (slots == nullptr || lens == nullptr) {
    cap = 512;
    slots = (uint8_t *)malloc((size_t)cap * vf::MAX_FRAME);
    lens = (uint8_t *)malloc(cap);
  }
  g_ring.init(slots, lens, cap);

  vf_hw::begin();
  load_descriptors();
  start_ble();

  attachInterrupt(digitalPinToInterrupt(vf_hw::PIN_KNOCK), on_knock, RISING);
  xTaskCreatePinnedToCore(sampler_task, "sampler", 6144, nullptr, 5, &g_sampler, 1);
  esp_timer_create_args_t args = {};
  args.callback = on_tick;
  args.name = "tick";
  esp_timer_create(&args, &g_timer);
  g_tick_base_us = (uint64_t)esp_timer_get_time() + TICK_US;
  esp_timer_start_periodic(g_timer, TICK_US);
  Serial.printf("ViaForm hub %s ready, ring %lu frames\n", g_serial, (unsigned long)cap);
}

void loop() {
  if (g_connected && g_conn_params_tries < 3) {
    // 15 to 30 ms connection interval, no latency, 4 s supervision timeout; retried when refused.
    g_conn_params_tries = g_server->requestConnParams(g_server->getConnId(), 12, 24, 0, 400) ? 3 : g_conn_params_tries + 1;
  }
  send_some();
  console();
  if (g_led_on && (int32_t)(millis() - g_led_off_ms) >= 0) {
    digitalWrite(vf_hw::PIN_LED, HIGH);
    g_led_on = false;
  }
  if (g_setup_open && millis() > g_setup_until_ms) g_setup_open = false;
  delay(g_connected ? 2 : 20);
}
