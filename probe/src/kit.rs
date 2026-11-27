//! Kit K1: the probes, their raw codes, and the nominal descriptors the hub serves when a probe
//! EEPROM is blank (`PROTOCOL.md`, section 4.4).
//!
//! A nominal calibration comes from the datasheets, not from a measurement: its certificate says
//! so (`traceability: none`) and its uncertainty is wide. A real calibration
//! ([`crate::calibrate`]) replaces it.

use crate::descriptor::{BudgetLine, CalibrationDescriptor, ChannelDescriptor, ProbeDescriptor};

/// Standard gravity, m/s², used to turn reference masses into forces.
pub const G_STANDARD: f64 = 9.806_65;

/// Model names of the K1 probes.
pub const MODEL_BRIDGE: &str = "VF-BRIDGE-2";
pub const MODEL_TC: &str = "VF-TC-2";
pub const MODEL_POWER: &str = "VF-PWR-1";
pub const MODEL_AMBIENT: &str = "VF-HUB-AMB";

/// Port of each probe on the E1 prototype (port 0 is the hub itself).
pub const PORT_AMBIENT: u8 = 0;
pub const PORT_BRIDGE: u8 = 1;
pub const PORT_TC: u8 = 2;
pub const PORT_POWER: u8 = 3;

/// Date written in the nominal descriptors.
pub const NOMINAL_DATE: &str = "2026-11-27";

// ------------------------------------------------------------------ ADS1220 bridge probe

/// ADS1220 programmable gain used for both bridge channels.
pub const ADS1220_GAIN: f64 = 128.0;
/// Codes per unit of ratiometric input (`V_in / V_ref`) at the gain above: `gain x 2^23`.
pub const ADS1220_COUNTS_PER_RATIO: f64 = ADS1220_GAIN * 8_388_608.0;
/// Load cell of the K1 kit: 5 kg, 2 mV/V nominal.
pub const LOAD_CELL_CAPACITY_N: f64 = 5.0 * G_STANDARD;
pub const LOAD_CELL_MV_PER_V: f64 = 2.0;
/// Strain gauge: 350 ohm, gauge factor 2.0 nominal, quarter bridge.
pub const GAUGE_FACTOR: f64 = 2.0;

/// Newtons per ADS1220 code for a load cell of `mv_per_v` and `capacity_n` (ratiometric).
pub fn load_cell_n_per_count(capacity_n: f64, mv_per_v: f64) -> f64 {
    capacity_n / (mv_per_v * 1e-3 * ADS1220_COUNTS_PER_RATIO)
}

/// Strain per ADS1220 code for a quarter bridge (small-strain linear form `e = 4 Vo / (GF Vex)`).
pub fn quarter_bridge_strain_per_count(gauge_factor: f64) -> f64 {
    4.0 / (gauge_factor * ADS1220_COUNTS_PER_RATIO)
}

// ------------------------------------------------------------------ MAX31856, INA228, BME280

/// MAX31856 linearised thermocouple code (19 bits signed): 2^-7 °C per code.
pub const MAX31856_DEGC_PER_COUNT: f64 = 0.007_812_5;
/// INA228 shunt voltage code (20 bits, ADCRANGE = 0): 312.5 nV per code.
pub const INA228_VSHUNT_V_PER_COUNT: f64 = 312.5e-9;
/// INA228 bus voltage code (20 bits): 195.3125 µV per code.
pub const INA228_VBUS_V_PER_COUNT: f64 = 195.3125e-6;
/// Shunt of the K1 power probe (Adafruit 5832 style board): 15 mΩ.
pub const POWER_SHUNT_OHM: f64 = 0.015;
/// BME280 compensated outputs (Bosch integer routines): 0.01 °C, Pa in Q24.8, %RH in Q22.10.
pub const BME280_DEGC_PER_COUNT: f64 = 0.01;
pub const BME280_PA_PER_COUNT: f64 = 1.0 / 256.0;
pub const BME280_PERCENT_PER_COUNT: f64 = 1.0 / 1024.0;

fn nominal_cal(model: &str, voie: u8, coeffs: Vec<f64>, u: f64, budget: Vec<BudgetLine>) -> CalibrationDescriptor {
    CalibrationDescriptor {
        id: format!("nominal-{}-{voie}", model.to_ascii_lowercase()),
        date: NOMINAL_DATE.into(),
        valid_until: None,
        method: "factory".into(),
        coeffs,
        u,
        k: 2.0,
        certificate: Some("NOMINAL".into()),
        issuer: Some("datasheet nominal, not calibrated".into()),
        traceability: Some("none".into()),
        budget: Some(budget),
    }
}

fn line(source: &str, u: f64) -> BudgetLine {
    BudgetLine {
        source: source.into(),
        u,
        type_a: false,
    }
}

/// Rectangular law of half-width `a`.
fn rect(a: f64) -> f64 {
    a / 3f64.sqrt()
}

/// Bridge probe: voie 0 load cell (force), voie 1 quarter-bridge strain gauge.
pub fn bridge_descriptor(serial: &str) -> ProbeDescriptor {
    let c_force = load_cell_n_per_count(LOAD_CELL_CAPACITY_N, LOAD_CELL_MV_PER_V);
    let c_strain = quarter_bridge_strain_per_count(GAUGE_FACTOR);
    // Cheap load cells: sensitivity within 10 % of 2 mV/V, zero within 1 % FS.
    let f_sens = rect(0.10 * LOAD_CELL_CAPACITY_N);
    let f_zero = rect(0.01 * LOAD_CELL_CAPACITY_N);
    // Gauge factor within 1 %, bridge completion 0.1 %, at 3000 µm/m.
    let s_gf = rect(0.01 * 3e-3);
    let s_zero = rect(0.001 * 3e-3);
    ProbeDescriptor {
        v: 1,
        model: MODEL_BRIDGE.into(),
        serial: serial.into(),
        hw_rev: "E1".into(),
        chip: "ADS1220".into(),
        made: Some(NOMINAL_DATE.into()),
        channels: vec![
            ChannelDescriptor {
                voie: 0,
                quantity: "force".into(),
                unit: "N".into(),
                label: Some("load cell 5 kg".into()),
                max_rate_hz: 80,
                range: [-LOAD_CELL_CAPACITY_N, LOAD_CELL_CAPACITY_N],
                raw_bits: 24,
                calibration: Some(nominal_cal(
                    MODEL_BRIDGE,
                    0,
                    vec![0.0, c_force],
                    (f_sens * f_sens + f_zero * f_zero).sqrt(),
                    vec![line("sensitivity tolerance", f_sens), line("zero offset", f_zero)],
                )),
            },
            ChannelDescriptor {
                voie: 1,
                quantity: "strain".into(),
                unit: "m/m".into(),
                label: Some("strain gauge 350 ohm, quarter bridge".into()),
                max_rate_hz: 80,
                range: [-3e-3, 3e-3],
                raw_bits: 24,
                calibration: Some(nominal_cal(
                    MODEL_BRIDGE,
                    1,
                    vec![0.0, c_strain],
                    (s_gf * s_gf + s_zero * s_zero).sqrt(),
                    vec![line("gauge factor tolerance", s_gf), line("bridge completion", s_zero)],
                )),
            },
        ],
    }
}

/// Two type K thermocouples on two MAX31856.
pub fn tc_descriptor(serial: &str) -> ProbeDescriptor {
    // Type K standard tolerance 2.2 °C, MAX31856 cold junction 0.7 °C.
    let tol = rect(2.2);
    let cj = rect(0.7);
    let ch = |voie: u8| ChannelDescriptor {
        voie,
        quantity: "temperature".into(),
        unit: "degC".into(),
        label: Some(format!("thermocouple K #{}", voie + 1)),
        max_rate_hz: 10,
        range: [-200.0, 1250.0],
        raw_bits: 19,
        calibration: Some(nominal_cal(
            MODEL_TC,
            voie,
            vec![0.0, MAX31856_DEGC_PER_COUNT],
            (tol * tol + cj * cj).sqrt(),
            vec![line("thermocouple tolerance (class 2)", tol), line("cold junction", cj)],
        )),
    };
    ProbeDescriptor {
        v: 1,
        model: MODEL_TC.into(),
        serial: serial.into(),
        hw_rev: "E1".into(),
        chip: "MAX31856".into(),
        made: Some(NOMINAL_DATE.into()),
        channels: vec![ch(0), ch(1)],
    }
}

/// INA228: voie 0 current (from the shunt voltage), voie 1 bus voltage.
pub fn power_descriptor(serial: &str) -> ProbeDescriptor {
    let i_fs = 163.84e-3 / POWER_SHUNT_OHM;
    let i_shunt = rect(0.01 * i_fs);
    let i_off = rect(1e-6 / POWER_SHUNT_OHM);
    let v_gain = rect(0.0005 * 85.0);
    let v_off = rect(1e-3);
    ProbeDescriptor {
        v: 1,
        model: MODEL_POWER.into(),
        serial: serial.into(),
        hw_rev: "E1".into(),
        chip: "INA228".into(),
        made: Some(NOMINAL_DATE.into()),
        channels: vec![
            ChannelDescriptor {
                voie: 0,
                quantity: "current".into(),
                unit: "A".into(),
                label: Some("current, 15 mohm shunt".into()),
                max_rate_hz: 160,
                range: [-i_fs, i_fs],
                raw_bits: 20,
                calibration: Some(nominal_cal(
                    MODEL_POWER,
                    0,
                    vec![0.0, INA228_VSHUNT_V_PER_COUNT / POWER_SHUNT_OHM],
                    (i_shunt * i_shunt + i_off * i_off).sqrt(),
                    vec![line("shunt tolerance 1 %", i_shunt), line("offset", i_off)],
                )),
            },
            ChannelDescriptor {
                voie: 1,
                quantity: "voltage".into(),
                unit: "V".into(),
                label: Some("bus voltage".into()),
                max_rate_hz: 160,
                range: [0.0, 85.0],
                raw_bits: 20,
                calibration: Some(nominal_cal(
                    MODEL_POWER,
                    1,
                    vec![0.0, INA228_VBUS_V_PER_COUNT],
                    (v_gain * v_gain + v_off * v_off).sqrt(),
                    vec![line("gain error", v_gain), line("offset", v_off)],
                )),
            },
        ],
    }
}

/// The hub's BME280 (port 0): temperature, pressure, humidity.
pub fn ambient_descriptor(hub_serial: &str) -> ProbeDescriptor {
    let ch = |voie: u8, q: &str, unit: &str, label: &str, range: [f64; 2], c1: f64, u: f64| {
        ChannelDescriptor {
            voie,
            quantity: q.into(),
            unit: unit.into(),
            label: Some(label.into()),
            max_rate_hz: 1,
            range,
            raw_bits: 32,
            calibration: Some(nominal_cal(
                MODEL_AMBIENT,
                voie,
                vec![0.0, c1],
                u,
                vec![line("datasheet absolute accuracy", u)],
            )),
        }
    };
    ProbeDescriptor {
        v: 1,
        model: MODEL_AMBIENT.into(),
        serial: hub_serial.into(),
        hw_rev: "E1".into(),
        chip: "BME280".into(),
        made: Some(NOMINAL_DATE.into()),
        channels: vec![
            ch(0, "temperature", "degC", "ambient temperature", [-40.0, 85.0], BME280_DEGC_PER_COUNT, rect(1.0)),
            ch(1, "pressure", "Pa", "ambient pressure", [30_000.0, 110_000.0], BME280_PA_PER_COUNT, rect(100.0)),
            ch(2, "ratio", "%", "relative humidity", [0.0, 100.0], BME280_PERCENT_PER_COUNT, rect(3.0)),
        ],
    }
}

/// Built-in descriptor for a port of the E1 prototype, with a probe serial.
pub fn builtin_descriptor(port: u8, serial: &str) -> Option<ProbeDescriptor> {
    match port {
        PORT_AMBIENT => Some(ambient_descriptor(serial)),
        PORT_BRIDGE => Some(bridge_descriptor(serial)),
        PORT_TC => Some(tc_descriptor(serial)),
        PORT_POWER => Some(power_descriptor(serial)),
        _ => None,
    }
}

/// "Virtual TEDS" for a Qwiic board found at an I2C address with no EEPROM: the model the
/// public registry proposes; the user confirms it in the app.
pub fn virtual_descriptor(i2c_addr: u8, serial: &str) -> Option<ProbeDescriptor> {
    match i2c_addr {
        0x40..=0x4F => Some(power_descriptor(serial)),
        0x76 | 0x77 => Some(ambient_descriptor(serial)),
        _ => None,
    }
}

/// Serial the E1 firmware gives a probe without EEPROM: `E1`, 4 hex digits of the hub, `P`,
/// then the port digit. Always 8 ASCII characters, so the firmware patches it in place in the
/// generated CBOR.
pub fn e1_probe_serial(hub_serial: &str, port: u8) -> String {
    format!("E1{:0>4}P{}", &hub_serial[hub_serial.len().saturating_sub(4)..], port % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_descriptor_checks_and_round_trips() {
        for port in 0..4 {
            let d = builtin_descriptor(port, &e1_probe_serial("7F3A", port)).unwrap();
            d.check().unwrap_or_else(|e| panic!("port {port}: {e}"));
            let b = d.to_cbor();
            assert!(b.len() < 2046, "port {port}: {} bytes", b.len());
            assert_eq!(ProbeDescriptor::from_cbor(&b).unwrap(), d);
        }
    }

    #[test]
    fn nominal_scales() {
        // 5 kg at 2 mV/V and gain 128 is 2^23 x 128 x 0.002 = 2 147 483.6 codes.
        let c = load_cell_n_per_count(LOAD_CELL_CAPACITY_N, LOAD_CELL_MV_PER_V);
        assert!((LOAD_CELL_CAPACITY_N / c - 2_147_483.648).abs() < 1e-3);
        assert_eq!(e1_probe_serial("7F3A", 1), "E17F3AP1");
        assert_eq!(e1_probe_serial("7F3A", 1).len(), 8);
    }
}
