// SPDX-License-Identifier: MIT OR Apache-2.0
#include "vf_sensors.h"

#include <SPI.h>
#include <Wire.h>

#include "vf_proto.h"

namespace vf_hw {
namespace {

SPISettings ADS_SPI(2000000, MSBFIRST, SPI_MODE1);
SPISettings TC_SPI(2000000, MSBFIRST, SPI_MODE1);

bool g_ads = false, g_tc[2] = {false, false}, g_ina = false, g_bme = false;

// ---------------------------------------------------------------- ADS1220

constexpr uint8_t ADS_RESET = 0x06, ADS_START = 0x08;
constexpr uint8_t ADS_WREG = 0x40, ADS_RREG = 0x20;

void ads_wreg(uint8_t reg, uint8_t v) {
  SPI.beginTransaction(ADS_SPI);
  digitalWrite(PIN_ADS_CS, LOW);
  SPI.transfer(ADS_WREG | (reg << 2));
  SPI.transfer(v);
  digitalWrite(PIN_ADS_CS, HIGH);
  SPI.endTransaction();
}

uint8_t ads_rreg(uint8_t reg) {
  SPI.beginTransaction(ADS_SPI);
  digitalWrite(PIN_ADS_CS, LOW);
  SPI.transfer(ADS_RREG | (reg << 2));
  uint8_t v = SPI.transfer(0xFF);
  digitalWrite(PIN_ADS_CS, HIGH);
  SPI.endTransaction();
  return v;
}

void ads_cmd(uint8_t c) {
  SPI.beginTransaction(ADS_SPI);
  digitalWrite(PIN_ADS_CS, LOW);
  SPI.transfer(c);
  digitalWrite(PIN_ADS_CS, HIGH);
  SPI.endTransaction();
}

// Register 0: MUX[7:4], GAIN[3:1] = 128, PGA enabled.
uint8_t ads_reg0(uint8_t voie) { return (uint8_t)(((voie == 0 ? 0x0 : 0x5) << 4) | (7 << 1)); }

// ---------------------------------------------------------------- MAX31856

int tc_cs(uint8_t voie) { return voie == 0 ? PIN_TC1_CS : PIN_TC2_CS; }

void tc_write(uint8_t voie, uint8_t reg, uint8_t v) {
  SPI.beginTransaction(TC_SPI);
  digitalWrite(tc_cs(voie), LOW);
  SPI.transfer(reg | 0x80);
  SPI.transfer(v);
  digitalWrite(tc_cs(voie), HIGH);
  SPI.endTransaction();
}

void tc_read_regs(uint8_t voie, uint8_t reg, uint8_t *out, int n) {
  SPI.beginTransaction(TC_SPI);
  digitalWrite(tc_cs(voie), LOW);
  SPI.transfer(reg & 0x7F);
  for (int i = 0; i < n; i++) out[i] = SPI.transfer(0xFF);
  digitalWrite(tc_cs(voie), HIGH);
  SPI.endTransaction();
}

// ---------------------------------------------------------------- I2C helpers

bool i2c_read(uint8_t addr, uint8_t reg, uint8_t *out, size_t n) {
  Wire.beginTransmission(addr);
  Wire.write(reg);
  if (Wire.endTransmission(false) != 0) return false;
  if (Wire.requestFrom((int)addr, (int)n) != (int)n) return false;
  for (size_t i = 0; i < n; i++) out[i] = Wire.read();
  return true;
}

bool i2c_write16(uint8_t addr, uint8_t reg, uint16_t v) {
  Wire.beginTransmission(addr);
  Wire.write(reg);
  Wire.write(v >> 8);
  Wire.write(v & 0xFF);
  return Wire.endTransmission() == 0;
}

bool i2c_write8(uint8_t addr, uint8_t reg, uint8_t v) {
  Wire.beginTransmission(addr);
  Wire.write(reg);
  Wire.write(v);
  return Wire.endTransmission() == 0;
}

// ---------------------------------------------------------------- BME280 (Bosch integer compensation)

struct BmeCal {
  uint16_t T1; int16_t T2, T3;
  uint16_t P1; int16_t P2, P3, P4, P5, P6, P7, P8, P9;
  uint8_t H1, H3; int16_t H2, H4, H5; int8_t H6;
} g_cal;
int32_t g_t_fine = 0;

int32_t bme_t(int32_t adc) {
  int32_t v1 = ((((adc >> 3) - ((int32_t)g_cal.T1 << 1))) * ((int32_t)g_cal.T2)) >> 11;
  int32_t v2 = (((((adc >> 4) - ((int32_t)g_cal.T1)) * ((adc >> 4) - ((int32_t)g_cal.T1))) >> 12) * ((int32_t)g_cal.T3)) >> 14;
  g_t_fine = v1 + v2;
  return (g_t_fine * 5 + 128) >> 8;
}

uint32_t bme_p(int32_t adc) {
  int64_t v1 = (int64_t)g_t_fine - 128000;
  int64_t v2 = v1 * v1 * (int64_t)g_cal.P6;
  v2 = v2 + ((v1 * (int64_t)g_cal.P5) << 17);
  v2 = v2 + (((int64_t)g_cal.P4) << 35);
  v1 = ((v1 * v1 * (int64_t)g_cal.P3) >> 8) + ((v1 * (int64_t)g_cal.P2) << 12);
  v1 = ((((int64_t)1) << 47) + v1) * ((int64_t)g_cal.P1) >> 33;
  if (v1 == 0) return 0;
  int64_t p = 1048576 - adc;
  p = (((p << 31) - v2) * 3125) / v1;
  v1 = (((int64_t)g_cal.P9) * (p >> 13) * (p >> 13)) >> 25;
  v2 = (((int64_t)g_cal.P8) * p) >> 19;
  p = ((p + v1 + v2) >> 8) + (((int64_t)g_cal.P7) << 4);
  return (uint32_t)p;
}

uint32_t bme_h(int32_t adc) {
  int32_t v = g_t_fine - 76800;
  v = (((((adc << 14) - (((int32_t)g_cal.H4) << 20) - (((int32_t)g_cal.H5) * v)) + 16384) >> 15) *
       (((((((v * ((int32_t)g_cal.H6)) >> 10) * (((v * ((int32_t)g_cal.H3)) >> 11) + 32768)) >> 10) + 2097152) *
             ((int32_t)g_cal.H2) + 8192) >> 14));
  v = v - (((((v >> 15) * (v >> 15)) >> 7) * ((int32_t)g_cal.H1)) >> 4);
  v = v < 0 ? 0 : v;
  v = v > 419430400 ? 419430400 : v;
  return (uint32_t)(v >> 12);
}

bool bme_init() {
  uint8_t id = 0;
  if (!i2c_read(ADDR_BME280, 0xD0, &id, 1) || id != 0x60) return false;
  uint8_t c[26], h[7];
  if (!i2c_read(ADDR_BME280, 0x88, c, 26) || !i2c_read(ADDR_BME280, 0xE1, h, 7)) return false;
  auto u16 = [&](int i) { return (uint16_t)(c[i] | (c[i + 1] << 8)); };
  g_cal.T1 = u16(0); g_cal.T2 = (int16_t)u16(2); g_cal.T3 = (int16_t)u16(4);
  g_cal.P1 = u16(6);
  int16_t *p = &g_cal.P2;
  for (int i = 0; i < 8; i++) p[i] = (int16_t)u16(8 + 2 * i);
  g_cal.H1 = c[25];
  g_cal.H2 = (int16_t)(h[0] | (h[1] << 8));
  g_cal.H3 = h[2];
  g_cal.H4 = (int16_t)(((int8_t)h[3] << 4) | (h[4] & 0x0F));
  g_cal.H5 = (int16_t)(((int8_t)h[5] << 4) | (h[4] >> 4));
  g_cal.H6 = (int8_t)h[6];
  // Humidity x1, then temperature x1, pressure x1, normal mode; standby 1000 ms, no filter.
  return i2c_write8(ADDR_BME280, 0xF2, 0x01) && i2c_write8(ADDR_BME280, 0xF5, 0xA0) &&
         i2c_write8(ADDR_BME280, 0xF4, 0x27);
}

// ---------------------------------------------------------------- EEPROM 24C32

bool ee_read(uint8_t addr, uint16_t at, uint8_t *out, uint16_t n) {
  while (n > 0) {
    uint16_t k = n > 64 ? 64 : n;
    Wire.beginTransmission(addr);
    Wire.write(at >> 8);
    Wire.write(at & 0xFF);
    if (Wire.endTransmission(false) != 0) return false;
    if (Wire.requestFrom((int)addr, (int)k) != (int)k) return false;
    for (uint16_t i = 0; i < k; i++) out[i] = Wire.read();
    out += k; at += k; n -= k;
  }
  return true;
}

bool ee_write(uint8_t addr, uint16_t at, const uint8_t *in, uint16_t n) {
  while (n > 0) {
    uint16_t room = 32 - (at % 32);  // stay inside one 32-byte page
    uint16_t k = n < room ? n : room;
    Wire.beginTransmission(addr);
    Wire.write(at >> 8);
    Wire.write(at & 0xFF);
    Wire.write(in, k);
    if (Wire.endTransmission() != 0) return false;
    // Acknowledge polling: the chip answers again when the page is written (5 ms max).
    uint32_t t0 = millis();
    for (;;) {
      Wire.beginTransmission(addr);
      if (Wire.endTransmission() == 0) break;
      if (millis() - t0 > 20) return false;
    }
    in += k; at += k; n -= k;
  }
  return true;
}

}  // namespace

void begin() {
  pinMode(PIN_ADS_CS, OUTPUT);
  pinMode(PIN_TC1_CS, OUTPUT);
  pinMode(PIN_TC2_CS, OUTPUT);
  digitalWrite(PIN_ADS_CS, HIGH);
  digitalWrite(PIN_TC1_CS, HIGH);
  digitalWrite(PIN_TC2_CS, HIGH);
  pinMode(PIN_ADS_DRDY, INPUT_PULLUP);
  SPI.begin();  // XIAO ESP32-S3 default SPI: SCK D8, MISO D9, MOSI D10
  Wire.begin(PIN_SDA, PIN_SCL, 400000);

  ads_cmd(ADS_RESET);
  delay(1);
  ads_wreg(0, ads_reg0(0));
  ads_wreg(1, 0x80);  // DR = 330 SPS (normal mode), single-shot, temperature sensor off
  ads_wreg(2, 0x40);  // external reference REFP0/REFN0 (ratiometric), no 50/60 Hz filter
  ads_wreg(3, 0x00);
  g_ads = ads_rreg(1) == 0x80 && ads_rreg(2) == 0x40;

  for (uint8_t v = 0; v < 2; v++) {
    tc_write(v, 0x00, 0x80);  // CR0: automatic conversion, 60 Hz rejection
    tc_write(v, 0x01, 0x03);  // CR1: 1 sample, type K
    uint8_t cr1 = 0;
    tc_read_regs(v, 0x01, &cr1, 1);
    g_tc[v] = cr1 == 0x03;
  }

  uint8_t id[2] = {0, 0};
  g_ina = i2c_read(ADDR_INA228, 0x3E, id, 2) && id[0] == 0x54 && id[1] == 0x49;
  if (g_ina) {
    i2c_write16(ADDR_INA228, 0x00, 0x0000);  // CONFIG: ADCRANGE 0 (+-163.84 mV)
    // ADC_CONFIG: continuous shunt + bus + temperature, 540 us each, 4 averages (about 4.5 ms).
    i2c_write16(ADDR_INA228, 0x01, 0xF901);
  }
  g_bme = bme_init();
}

bool ads_present() { return g_ads; }

void ads_start(uint8_t voie) {
  ads_wreg(0, ads_reg0(voie));
  ads_cmd(ADS_START);
}

bool ads_read(int32_t *raw) {
  uint32_t t0 = micros();
  while (digitalRead(PIN_ADS_DRDY) == HIGH) {
    if (micros() - t0 > 5000) return false;
  }
  SPI.beginTransaction(ADS_SPI);
  digitalWrite(PIN_ADS_CS, LOW);
  uint32_t v = ((uint32_t)SPI.transfer(0xFF) << 16) | ((uint32_t)SPI.transfer(0xFF) << 8) | SPI.transfer(0xFF);
  digitalWrite(PIN_ADS_CS, HIGH);
  SPI.endTransaction();
  if (v & 0x800000) v |= 0xFF000000;  // sign-extend 24 bits
  *raw = (int32_t)v;
  return true;
}

bool tc_present(uint8_t voie) { return voie < 2 && g_tc[voie]; }

bool tc_read(uint8_t voie, int32_t *raw) {
  if (!tc_present(voie)) return false;
  uint8_t b[4];
  tc_read_regs(voie, 0x0C, b, 4);  // LTCBH, LTCBM, LTCBL, SR
  if (b[3] & 0x01) return false;   // open thermocouple
  int32_t v = (int32_t)(((uint32_t)b[0] << 16) | ((uint32_t)b[1] << 8) | b[2]) >> 5;
  if (v & 0x40000) v |= ~0x7FFFF;  // sign-extend 19 bits
  *raw = v;
  return true;
}

bool ina_present() { return g_ina; }

bool ina_read(uint8_t voie, int32_t *raw) {
  uint8_t b[3];
  if (!i2c_read(ADDR_INA228, voie == 0 ? 0x04 : 0x05, b, 3)) return false;
  uint32_t v = (((uint32_t)b[0] << 16) | ((uint32_t)b[1] << 8) | b[2]) >> 4;
  if (voie == 0 && (v & 0x80000)) v |= 0xFFF00000;  // shunt voltage is signed
  *raw = (int32_t)v;
  return true;
}

bool bme_present() { return g_bme; }

bool bme_read(int32_t out[3]) {
  uint8_t d[8];
  if (!g_bme || !i2c_read(ADDR_BME280, 0xF7, d, 8)) return false;
  int32_t adc_p = ((int32_t)d[0] << 12) | ((int32_t)d[1] << 4) | (d[2] >> 4);
  int32_t adc_t = ((int32_t)d[3] << 12) | ((int32_t)d[4] << 4) | (d[5] >> 4);
  int32_t adc_h = ((int32_t)d[6] << 8) | d[7];
  out[0] = bme_t(adc_t);
  out[1] = (int32_t)bme_p(adc_p);
  out[2] = (int32_t)bme_h(adc_h);
  return true;
}

bool eeprom_present(uint8_t port) {
  if (port >= 4 || EEPROM_ADDR[port] == 0) return false;
  Wire.beginTransmission(EEPROM_ADDR[port]);
  return Wire.endTransmission() == 0;
}

int eeprom_read_descriptor(uint8_t port, uint8_t *buf, uint16_t cap) {
  if (!eeprom_present(port)) return -1;
  uint8_t h[4];
  if (!ee_read(EEPROM_ADDR[port], 0, h, 4)) return -1;
  uint16_t len = h[0] | (h[1] << 8), crc = h[2] | (h[3] << 8);
  if (len == 0xFFFF || len == 0) return 0;  // blank
  if (len > cap || len > EEPROM_SIZE - 4) return -1;
  if (!ee_read(EEPROM_ADDR[port], 4, buf, len)) return -1;
  return vf::crc16(buf, len) == crc ? len : -1;
}

bool eeprom_write_descriptor(uint8_t port, const uint8_t *desc, uint16_t len) {
  if (!eeprom_present(port) || len > EEPROM_SIZE - 4) return false;
  uint16_t crc = vf::crc16(desc, len);
  uint8_t h[4] = {(uint8_t)len, (uint8_t)(len >> 8), (uint8_t)crc, (uint8_t)(crc >> 8)};
  // Body first, header last: a write cut halfway leaves a CRC that fails, never a half
  // descriptor that passes.
  return ee_write(EEPROM_ADDR[port], 4, desc, len) && ee_write(EEPROM_ADDR[port], 0, h, 4);
}

bool eeprom_erase(uint8_t port) {
  uint8_t ff[4] = {0xFF, 0xFF, 0xFF, 0xFF};
  return eeprom_present(port) && ee_write(EEPROM_ADDR[port], 0, ff, 4);
}

}  // namespace vf_hw
