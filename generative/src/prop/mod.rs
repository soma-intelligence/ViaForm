//! Propeller design for the 2306 quad motor: polar lookup, blade element momentum, loft.
//!
//! Everything inside `prop` is SI (m, s, N, W, Pa, kg/m^3, rad). Millimetres appear only where a
//! mesh is built (`solid::Mesh` is in mm).

pub mod acoustics;
pub mod bemt;
pub mod blade;
pub mod loft;
pub mod motor;
pub mod optimize;
pub mod plot;
pub mod polar;
pub mod structure;
pub mod validate;

/// Hover thrust one motor must give: 823 g all-up mass over 4 motors, in newtons.
pub const HOVER_THRUST_N: f64 = 2.018;
/// Largest rotor disc diameter the frame allows, in metres (131.8 mm).
pub const FRAME_MAX_DIAMETER_M: f64 = 0.1318;
/// Height of the band over the hub base the blade must stay inside, in metres (6.8 mm).
pub const FRAME_BAND_M: f64 = 0.0068;

/// The air the rotor works in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    /// Density in kg/m^3.
    pub rho: f64,
    /// Speed of sound in m/s.
    pub c: f64,
    /// Dynamic viscosity in Pa s.
    pub mu: f64,
    /// Temperature in degrees Celsius.
    pub temp_c: f64,
    /// Relative humidity, 0 to 1.
    pub rh: f64,
}

impl Air {
    /// ISA sea level at 15 C and 50 % relative humidity.
    pub fn sea_level() -> Air {
        Air { rho: 1.225, c: 340.3, mu: 1.81e-5, temp_c: 15.0, rh: 0.5 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sea_level_values() {
        let a = Air::sea_level();
        assert_eq!((a.rho, a.c, a.mu, a.temp_c, a.rh), (1.225, 340.3, 1.81e-5, 15.0, 0.5));
        assert_eq!(HOVER_THRUST_N, 2.018);
    }
}
