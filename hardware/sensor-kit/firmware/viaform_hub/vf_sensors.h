// K1 converters and probe EEPROMs on the E1 prototype (see ../../README.md for the wiring).
// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once

#include <Arduino.h>

namespace vf_hw {

// XIAO ESP32-S3 pins of the E1 prototype.
constexpr int PIN_ADS_CS = D0;
constexpr int PIN_ADS_DRDY = D1;
constexpr int PIN_TC1_CS = D2;
constexpr int PIN_TC2_CS = D3;
constexpr int PIN_SDA = D4;
constexpr int PIN_SCL = D5;
constexpr int PIN_SYNC = D6;   // tick output for the probes (one pulse per 160 Hz tick)
constexpr int PIN_KNOCK = D7;  // piezo knock input (rising edge)
constexpr int PIN_LED = LED_BUILTIN;  // user LED, active low
constexpr int PIN_BOOT = 0;    // BOOT button, held after reset opens the key setup window

constexpr uint8_t ADDR_INA228 = 0x40;
constexpr uint8_t ADDR_BME280 = 0x76;
// Probe EEPROMs (24C32, address straps): none on port 0 (the hub's own sensor).
constexpr uint8_t EEPROM_ADDR[4] = {0x00, 0x51, 0x52, 0x53};
// EEPROM layout: len u16 LE | crc16 u16 LE | CBOR descriptor.
constexpr uint16_t EEPROM_SIZE = 4096;

void begin();

// ADS1220: single-shot conversions, gain 128, 330 SPS, ratiometric on REFP0/REFN0.
// voie 0 = AIN0-AIN1 (load cell), voie 1 = AIN2-AIN3 (quarter bridge).
bool ads_present();
void ads_start(uint8_t voie);
// Result of the conversion started last; false if DRDY did not fall in time.
bool ads_read(int32_t *raw);

// MAX31856 #1 (voie 0) and #2 (voie 1), type K, continuous conversion, 60 Hz filter.
bool tc_present(uint8_t voie);
// Linearised thermocouple code, 19 bits signed, 2^-7 degC.
bool tc_read(uint8_t voie, int32_t *raw);

// INA228: voie 0 shunt voltage code (20 bits signed, 312.5 nV), voie 1 bus voltage (195.3125 uV).
bool ina_present();
bool ina_read(uint8_t voie, int32_t *raw);

// BME280: compensated temperature (0.01 degC), pressure (Pa, Q24.8), humidity (%RH, Q22.10).
bool bme_present();
bool bme_read(int32_t out[3]);

// Probe EEPROM. read: returns the descriptor length (0 = blank, -1 = absent or corrupt).
int eeprom_read_descriptor(uint8_t port, uint8_t *buf, uint16_t cap);
bool eeprom_write_descriptor(uint8_t port, const uint8_t *desc, uint16_t len);
bool eeprom_erase(uint8_t port);
bool eeprom_present(uint8_t port);

}  // namespace vf_hw
