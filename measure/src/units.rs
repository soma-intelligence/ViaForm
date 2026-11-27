//! Physical quantities and units.
//!
//! Every value in a record carries its unit as a short symbol (`"mm"`, `"degC"`, `"Hz"`). Each unit
//! belongs to exactly one [`Quantity`] and converts to the SI unit of that quantity by an affine
//! map `si = value * scale + offset` (the offset is only non-zero for °C and °F). Conversions
//! between quantities are refused: strain and angle are both dimensionless in SI, yet a strain is
//! never an angle.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// What a value measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    Length,
    Mass,
    Time,
    Force,
    Temperature,
    Frequency,
    Velocity,
    Acceleration,
    Angle,
    AngularVelocity,
    Pressure,
    Strain,
    Voltage,
    Current,
    Power,
    /// Dimensionless ratio: humidity, damping ratio, coverage, normalised audio.
    Ratio,
    /// Raw converter counts, before calibration.
    Count,
}

impl Quantity {
    /// The SI unit values of this quantity convert to.
    pub fn si_unit(self) -> Unit {
        match self {
            Quantity::Length => Unit::Metre,
            Quantity::Mass => Unit::Kilogram,
            Quantity::Time => Unit::Second,
            Quantity::Force => Unit::Newton,
            Quantity::Temperature => Unit::Kelvin,
            Quantity::Frequency => Unit::Hertz,
            Quantity::Velocity => Unit::MetrePerSecond,
            Quantity::Acceleration => Unit::MetrePerSecondSquared,
            Quantity::Angle => Unit::Radian,
            Quantity::AngularVelocity => Unit::RadianPerSecond,
            Quantity::Pressure => Unit::Pascal,
            Quantity::Strain => Unit::MetrePerMetre,
            Quantity::Voltage => Unit::Volt,
            Quantity::Current => Unit::Ampere,
            Quantity::Power => Unit::Watt,
            Quantity::Ratio => Unit::One,
            Quantity::Count => Unit::Count,
        }
    }

    /// Lower-case name used in messages.
    pub fn name(self) -> &'static str {
        match self {
            Quantity::Length => "length",
            Quantity::Mass => "mass",
            Quantity::Time => "time",
            Quantity::Force => "force",
            Quantity::Temperature => "temperature",
            Quantity::Frequency => "frequency",
            Quantity::Velocity => "velocity",
            Quantity::Acceleration => "acceleration",
            Quantity::Angle => "angle",
            Quantity::AngularVelocity => "angular velocity",
            Quantity::Pressure => "pressure",
            Quantity::Strain => "strain",
            Quantity::Voltage => "voltage",
            Quantity::Current => "current",
            Quantity::Power => "power",
            Quantity::Ratio => "ratio",
            Quantity::Count => "count",
        }
    }
}

impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A unit the record format knows. Serialised as its symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    Metre,
    Centimetre,
    Millimetre,
    Micrometre,
    Inch,
    Kilogram,
    Gram,
    Milligram,
    Second,
    Millisecond,
    Microsecond,
    Nanosecond,
    Newton,
    Kilonewton,
    Millinewton,
    PoundForce,
    Kelvin,
    Celsius,
    Fahrenheit,
    Hertz,
    Kilohertz,
    MetrePerSecond,
    MillimetrePerSecond,
    MetrePerSecondSquared,
    StandardGravity,
    Radian,
    Degree,
    RadianPerSecond,
    DegreePerSecond,
    RevolutionPerMinute,
    Pascal,
    Hectopascal,
    Kilopascal,
    Megapascal,
    Gigapascal,
    MetrePerMetre,
    Microstrain,
    Volt,
    Millivolt,
    Ampere,
    Milliampere,
    Watt,
    Milliwatt,
    One,
    Percent,
    PartPerMillion,
    Count,
}

const DEG: f64 = std::f64::consts::PI / 180.0;

impl Unit {
    /// Every unit, for parsing and tests.
    pub const ALL: [Unit; 47] = [
        Unit::Metre,
        Unit::Centimetre,
        Unit::Millimetre,
        Unit::Micrometre,
        Unit::Inch,
        Unit::Kilogram,
        Unit::Gram,
        Unit::Milligram,
        Unit::Second,
        Unit::Millisecond,
        Unit::Microsecond,
        Unit::Nanosecond,
        Unit::Newton,
        Unit::Kilonewton,
        Unit::Millinewton,
        Unit::PoundForce,
        Unit::Kelvin,
        Unit::Celsius,
        Unit::Fahrenheit,
        Unit::Hertz,
        Unit::Kilohertz,
        Unit::MetrePerSecond,
        Unit::MillimetrePerSecond,
        Unit::MetrePerSecondSquared,
        Unit::StandardGravity,
        Unit::Radian,
        Unit::Degree,
        Unit::RadianPerSecond,
        Unit::DegreePerSecond,
        Unit::RevolutionPerMinute,
        Unit::Pascal,
        Unit::Hectopascal,
        Unit::Kilopascal,
        Unit::Megapascal,
        Unit::Gigapascal,
        Unit::MetrePerMetre,
        Unit::Microstrain,
        Unit::Volt,
        Unit::Millivolt,
        Unit::Ampere,
        Unit::Milliampere,
        Unit::Watt,
        Unit::Milliwatt,
        Unit::One,
        Unit::Percent,
        Unit::PartPerMillion,
        Unit::Count,
    ];

    /// (quantity, scale, offset, canonical symbol, accepted aliases).
    fn spec(self) -> (Quantity, f64, f64, &'static str, &'static [&'static str]) {
        use Quantity as Q;
        match self {
            Unit::Metre => (Q::Length, 1.0, 0.0, "m", &[]),
            Unit::Centimetre => (Q::Length, 1e-2, 0.0, "cm", &[]),
            Unit::Millimetre => (Q::Length, 1e-3, 0.0, "mm", &[]),
            Unit::Micrometre => (Q::Length, 1e-6, 0.0, "um", &["µm", "μm"]),
            Unit::Inch => (Q::Length, 0.0254, 0.0, "in", &[]),
            Unit::Kilogram => (Q::Mass, 1.0, 0.0, "kg", &[]),
            Unit::Gram => (Q::Mass, 1e-3, 0.0, "g", &[]),
            Unit::Milligram => (Q::Mass, 1e-6, 0.0, "mg", &[]),
            Unit::Second => (Q::Time, 1.0, 0.0, "s", &[]),
            Unit::Millisecond => (Q::Time, 1e-3, 0.0, "ms", &[]),
            Unit::Microsecond => (Q::Time, 1e-6, 0.0, "us", &["µs", "μs"]),
            Unit::Nanosecond => (Q::Time, 1e-9, 0.0, "ns", &[]),
            Unit::Newton => (Q::Force, 1.0, 0.0, "N", &[]),
            Unit::Kilonewton => (Q::Force, 1e3, 0.0, "kN", &[]),
            Unit::Millinewton => (Q::Force, 1e-3, 0.0, "mN", &[]),
            Unit::PoundForce => (Q::Force, 4.448_221_615_260_5, 0.0, "lbf", &[]),
            Unit::Kelvin => (Q::Temperature, 1.0, 0.0, "K", &[]),
            Unit::Celsius => (Q::Temperature, 1.0, 273.15, "degC", &["°C"]),
            Unit::Fahrenheit => (
                Q::Temperature,
                5.0 / 9.0,
                273.15 - 32.0 * 5.0 / 9.0,
                "degF",
                &["°F"],
            ),
            Unit::Hertz => (Q::Frequency, 1.0, 0.0, "Hz", &[]),
            Unit::Kilohertz => (Q::Frequency, 1e3, 0.0, "kHz", &[]),
            Unit::MetrePerSecond => (Q::Velocity, 1.0, 0.0, "m/s", &[]),
            Unit::MillimetrePerSecond => (Q::Velocity, 1e-3, 0.0, "mm/s", &[]),
            Unit::MetrePerSecondSquared => (Q::Acceleration, 1.0, 0.0, "m/s2", &["m/s²", "m/s^2"]),
            Unit::StandardGravity => (Q::Acceleration, 9.806_65, 0.0, "gn", &[]),
            Unit::Radian => (Q::Angle, 1.0, 0.0, "rad", &[]),
            Unit::Degree => (Q::Angle, DEG, 0.0, "deg", &["°"]),
            Unit::RadianPerSecond => (Q::AngularVelocity, 1.0, 0.0, "rad/s", &[]),
            Unit::DegreePerSecond => (Q::AngularVelocity, DEG, 0.0, "deg/s", &["°/s"]),
            Unit::RevolutionPerMinute => (
                Q::AngularVelocity,
                2.0 * std::f64::consts::PI / 60.0,
                0.0,
                "rpm",
                &[],
            ),
            Unit::Pascal => (Q::Pressure, 1.0, 0.0, "Pa", &[]),
            Unit::Hectopascal => (Q::Pressure, 1e2, 0.0, "hPa", &["mbar"]),
            Unit::Kilopascal => (Q::Pressure, 1e3, 0.0, "kPa", &[]),
            Unit::Megapascal => (Q::Pressure, 1e6, 0.0, "MPa", &[]),
            Unit::Gigapascal => (Q::Pressure, 1e9, 0.0, "GPa", &[]),
            Unit::MetrePerMetre => (Q::Strain, 1.0, 0.0, "m/m", &[]),
            Unit::Microstrain => (Q::Strain, 1e-6, 0.0, "um/m", &["µm/m", "ustrain", "µε"]),
            Unit::Volt => (Q::Voltage, 1.0, 0.0, "V", &[]),
            Unit::Millivolt => (Q::Voltage, 1e-3, 0.0, "mV", &[]),
            Unit::Ampere => (Q::Current, 1.0, 0.0, "A", &[]),
            Unit::Milliampere => (Q::Current, 1e-3, 0.0, "mA", &[]),
            Unit::Watt => (Q::Power, 1.0, 0.0, "W", &[]),
            Unit::Milliwatt => (Q::Power, 1e-3, 0.0, "mW", &[]),
            Unit::One => (Q::Ratio, 1.0, 0.0, "1", &[]),
            Unit::Percent => (Q::Ratio, 1e-2, 0.0, "%", &["percent"]),
            Unit::PartPerMillion => (Q::Ratio, 1e-6, 0.0, "ppm", &[]),
            Unit::Count => (Q::Count, 1.0, 0.0, "count", &[]),
        }
    }

    /// The quantity this unit measures.
    pub fn quantity(self) -> Quantity {
        self.spec().0
    }

    /// Canonical symbol, as written in records.
    pub fn symbol(self) -> &'static str {
        self.spec().3
    }

    /// Value in the SI unit of the quantity.
    pub fn to_si(self, value: f64) -> f64 {
        let (_, scale, offset, _, _) = self.spec();
        value * scale + offset
    }

    /// Value in this unit from the SI unit of the quantity.
    pub fn from_si(self, si: f64) -> f64 {
        let (_, scale, offset, _, _) = self.spec();
        (si - offset) / scale
    }

    /// Factor applied to a difference (an uncertainty, a tolerance): no offset.
    pub fn delta_to_si(self, delta: f64) -> f64 {
        delta * self.spec().1
    }

    /// Convert an absolute value to another unit of the same quantity.
    pub fn convert(self, value: f64, to: Unit) -> Result<f64, UnitError> {
        self.check_same(to)?;
        Ok(to.from_si(self.to_si(value)))
    }

    /// Convert a difference (uncertainty, tolerance width) to another unit of the same quantity.
    pub fn convert_delta(self, delta: f64, to: Unit) -> Result<f64, UnitError> {
        self.check_same(to)?;
        Ok(self.delta_to_si(delta) / to.spec().1)
    }

    fn check_same(self, to: Unit) -> Result<(), UnitError> {
        if self.quantity() == to.quantity() {
            Ok(())
        } else {
            Err(UnitError::Incompatible { from: self, to })
        }
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.symbol())
    }
}

impl FromStr for Unit {
    type Err = UnitError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Unit::ALL
            .iter()
            .copied()
            .find(|u| {
                let (_, _, _, sym, aliases) = u.spec();
                sym == s || aliases.contains(&s)
            })
            .ok_or_else(|| UnitError::Unknown(s.to_string()))
    }
}

impl Serialize for Unit {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.symbol())
    }
}

impl<'de> Deserialize<'de> for Unit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// A unit problem.
#[derive(Debug, Clone, PartialEq)]
pub enum UnitError {
    /// The symbol is not a known unit.
    Unknown(String),
    /// The two units measure different quantities.
    Incompatible { from: Unit, to: Unit },
}

impl fmt::Display for UnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnitError::Unknown(s) => write!(
                f,
                "unknown unit `{s}` (known: {})",
                Unit::ALL
                    .iter()
                    .map(|u| u.symbol())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            UnitError::Incompatible { from, to } => write!(
                f,
                "cannot convert `{from}` ({}) to `{to}` ({})",
                from.quantity(),
                to.quantity()
            ),
        }
    }
}

impl std::error::Error for UnitError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
    }

    #[test]
    fn common_conversions() {
        assert!(close(
            Unit::Millimetre.convert(42.3, Unit::Metre).unwrap(),
            0.0423
        ));
        assert!(close(
            Unit::Inch.convert(1.0, Unit::Millimetre).unwrap(),
            25.4
        ));
        assert!(close(
            Unit::Gram.convert(4.31, Unit::Kilogram).unwrap(),
            0.00431
        ));
        assert!(close(
            Unit::Kilonewton.convert(1.5, Unit::Newton).unwrap(),
            1500.0
        ));
        assert!(close(
            Unit::PoundForce.convert(1.0, Unit::Newton).unwrap(),
            4.4482216152605
        ));
        assert!(close(
            Unit::Kilohertz.convert(1.1842, Unit::Hertz).unwrap(),
            1184.2
        ));
        assert!(close(
            Unit::StandardGravity
                .convert(1.0, Unit::MetrePerSecondSquared)
                .unwrap(),
            9.80665
        ));
        assert!(close(
            Unit::Degree.convert(180.0, Unit::Radian).unwrap(),
            std::f64::consts::PI
        ));
        assert!(close(
            Unit::RevolutionPerMinute
                .convert(60.0, Unit::RadianPerSecond)
                .unwrap(),
            2.0 * std::f64::consts::PI
        ));
        assert!(close(
            Unit::Megapascal.convert(1712.0, Unit::Gigapascal).unwrap(),
            1.712
        ));
        assert!(close(
            Unit::Microstrain
                .convert(410.0, Unit::MetrePerMetre)
                .unwrap(),
            4.1e-4
        ));
        assert!(close(Unit::Percent.convert(48.0, Unit::One).unwrap(), 0.48));
    }

    #[test]
    fn temperature_uses_offsets_for_values_but_not_for_deltas() {
        assert!(close(
            Unit::Celsius.convert(21.5, Unit::Kelvin).unwrap(),
            294.65
        ));
        assert!(close(
            Unit::Fahrenheit.convert(212.0, Unit::Celsius).unwrap(),
            100.0
        ));
        assert!(close(
            Unit::Fahrenheit.convert(32.0, Unit::Kelvin).unwrap(),
            273.15
        ));
        assert!(close(
            Unit::Celsius.convert_delta(0.5, Unit::Kelvin).unwrap(),
            0.5
        ));
        assert!(close(
            Unit::Fahrenheit.convert_delta(9.0, Unit::Celsius).unwrap(),
            5.0
        ));
    }

    #[test]
    fn conversion_round_trips_every_unit() {
        for u in Unit::ALL {
            let si = u.quantity().si_unit();
            let back = si.convert(u.convert(12.345, si).unwrap(), u).unwrap();
            assert!(close(back, 12.345), "{u}");
        }
    }

    #[test]
    fn incompatible_conversion_is_refused() {
        let err = Unit::Millimetre.convert(1.0, Unit::Hertz).unwrap_err();
        assert_eq!(
            err,
            UnitError::Incompatible {
                from: Unit::Millimetre,
                to: Unit::Hertz
            }
        );
        assert_eq!(
            err.to_string(),
            "cannot convert `mm` (length) to `Hz` (frequency)"
        );
        // Strain and angle are both dimensionless in SI, still different quantities.
        assert!(Unit::MetrePerMetre.convert(1.0, Unit::Radian).is_err());
    }

    #[test]
    fn symbols_parse_and_serialise() {
        for u in Unit::ALL {
            assert_eq!(u.symbol().parse::<Unit>().unwrap(), u);
            let json = serde_json::to_string(&u).unwrap();
            assert_eq!(serde_json::from_str::<Unit>(&json).unwrap(), u);
        }
        assert_eq!("°C".parse::<Unit>().unwrap(), Unit::Celsius);
        assert_eq!("µm".parse::<Unit>().unwrap(), Unit::Micrometre);
        assert_eq!(serde_json::to_string(&Unit::Celsius).unwrap(), "\"degC\"");
        let err = serde_json::from_str::<Unit>("\"furlong\"").unwrap_err();
        assert!(err.to_string().contains("unknown unit `furlong`"));
    }

    #[test]
    fn symbols_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for u in Unit::ALL {
            let (_, _, _, sym, aliases) = u.spec();
            assert!(seen.insert(sym), "{sym}");
            for a in aliases {
                assert!(seen.insert(a), "{a}");
            }
        }
    }
}
