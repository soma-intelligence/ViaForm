//! Raw code models of the K1 converters: what the chip would return for a physical value.
//!
//! Each model has its true constants (a load cell at 2.031 mV/V, not the nominal 2), a small
//! non-linearity, an offset and white noise in codes, close to the datasheets and to cheap
//! breakouts. The physical value comes from a [`Signal`].

use crate::kit::{
    ADS1220_COUNTS_PER_RATIO, BME280_DEGC_PER_COUNT, BME280_PA_PER_COUNT,
    BME280_PERCENT_PER_COUNT, INA228_VBUS_V_PER_COUNT, INA228_VSHUNT_V_PER_COUNT,
    MAX31856_DEGC_PER_COUNT,
};
use crate::sim::rng::Rng;

/// Physical value over true time (seconds since the hub started).
pub enum Signal {
    Constant(f64),
    /// `(from_s, value)` steps, sorted; before the first step the value is the first one's.
    Steps(Vec<(f64, f64)>),
    Sine {
        offset: f64,
        amplitude: f64,
        hz: f64,
    },
    Func(Box<dyn Fn(f64) -> f64 + Send>),
}

impl Signal {
    pub fn at(&self, t: f64) -> f64 {
        match self {
            Signal::Constant(v) => *v,
            Signal::Steps(s) => s
                .iter()
                .rev()
                .find(|(from, _)| t >= *from)
                .or(s.first())
                .map_or(0.0, |(_, v)| *v),
            Signal::Sine {
                offset,
                amplitude,
                hz,
            } => offset + amplitude * (2.0 * std::f64::consts::PI * hz * t).sin(),
            Signal::Func(f) => f(t),
        }
    }
}

impl std::fmt::Debug for Signal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Signal::Constant(v) => write!(f, "Constant({v})"),
            Signal::Steps(s) => write!(f, "Steps({s:?})"),
            Signal::Sine { offset, amplitude, hz } => write!(f, "Sine({offset}, {amplitude}, {hz})"),
            Signal::Func(_) => f.write_str("Func"),
        }
    }
}

fn clamp_signed(v: f64, bits: u32) -> i32 {
    let max = ((1i64 << (bits - 1)) - 1) as f64;
    v.round().clamp(-max - 1.0, max) as i32
}

/// A converter channel.
#[derive(Debug, Clone)]
pub enum Model {
    /// Load cell on the ADS1220 (ratiometric, PGA 128). Input: force, N.
    LoadCell {
        capacity_n: f64,
        mv_per_v: f64,
        /// Bow at mid scale, fraction of full scale.
        nonlinearity: f64,
        zero_counts: f64,
        noise_counts: f64,
    },
    /// Quarter-bridge gauge on the ADS1220. Input: strain, m/m.
    QuarterBridge {
        gauge_factor: f64,
        zero_counts: f64,
        noise_counts: f64,
    },
    /// Type K on a MAX31856. Input: temperature, °C.
    Thermocouple { error_c: f64, noise_counts: f64 },
    /// INA228 shunt channel. Input: current, A.
    Shunt {
        ohm: f64,
        offset_v: f64,
        noise_counts: f64,
    },
    /// INA228 bus voltage. Input: volts.
    BusVoltage { gain_error: f64, noise_counts: f64 },
    /// BME280 compensated outputs. Input: °C, Pa or %RH.
    Bme280Temperature { noise_counts: f64 },
    Bme280Pressure { noise_counts: f64 },
    Bme280Humidity { noise_counts: f64 },
}

impl Model {
    /// Raw code for a physical value.
    pub fn raw(&self, x: f64, rng: &mut Rng) -> i32 {
        match *self {
            Model::LoadCell {
                capacity_n,
                mv_per_v,
                nonlinearity,
                zero_counts,
                noise_counts,
            } => {
                let r = x / capacity_n;
                let bowed = r + nonlinearity * 4.0 * r * (1.0 - r.abs());
                let ratio = bowed * mv_per_v * 1e-3;
                clamp_signed(
                    ratio * ADS1220_COUNTS_PER_RATIO + zero_counts + noise_counts * rng.normal(),
                    24,
                )
            }
            Model::QuarterBridge {
                gauge_factor,
                zero_counts,
                noise_counts,
            } => {
                let g = gauge_factor * x;
                let ratio = g / 4.0 / (1.0 + g / 2.0);
                clamp_signed(
                    ratio * ADS1220_COUNTS_PER_RATIO + zero_counts + noise_counts * rng.normal(),
                    24,
                )
            }
            Model::Thermocouple {
                error_c,
                noise_counts,
            } => clamp_signed(
                (x + error_c) / MAX31856_DEGC_PER_COUNT + noise_counts * rng.normal(),
                19,
            ),
            Model::Shunt {
                ohm,
                offset_v,
                noise_counts,
            } => clamp_signed(
                (x * ohm + offset_v) / INA228_VSHUNT_V_PER_COUNT + noise_counts * rng.normal(),
                20,
            ),
            Model::BusVoltage {
                gain_error,
                noise_counts,
            } => (x * (1.0 + gain_error) / INA228_VBUS_V_PER_COUNT + noise_counts * rng.normal())
                .round()
                .clamp(0.0, 1_048_575.0) as i32,
            Model::Bme280Temperature { noise_counts } => {
                (x / BME280_DEGC_PER_COUNT + noise_counts * rng.normal()).round() as i32
            }
            Model::Bme280Pressure { noise_counts } => {
                (x / BME280_PA_PER_COUNT + noise_counts * rng.normal()).round() as i32
            }
            Model::Bme280Humidity { noise_counts } => {
                (x / BME280_PERCENT_PER_COUNT + noise_counts * rng.normal()).round() as i32
            }
        }
    }
}

/// The K1 channels with plausible true constants (each unit differs from the nominal).
pub fn k1_load_cell() -> Model {
    Model::LoadCell {
        capacity_n: crate::kit::LOAD_CELL_CAPACITY_N,
        mv_per_v: 2.031,
        nonlinearity: 2e-4,
        zero_counts: 3_412.0,
        noise_counts: 25.0,
    }
}

pub fn k1_gauge() -> Model {
    Model::QuarterBridge {
        gauge_factor: 2.06,
        zero_counts: -1_250.0,
        noise_counts: 12.0,
    }
}

pub fn k1_thermocouple(error_c: f64) -> Model {
    Model::Thermocouple {
        error_c,
        noise_counts: 1.5,
    }
}

pub fn k1_shunt() -> Model {
    Model::Shunt {
        ohm: 0.015_07,
        offset_v: 0.6e-6,
        noise_counts: 3.0,
    }
}

pub fn k1_bus() -> Model {
    Model::BusVoltage {
        gain_error: 2e-4,
        noise_counts: 4.0,
    }
}
