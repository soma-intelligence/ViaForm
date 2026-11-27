//! ASTM E1876 (impulse excitation of vibration): Young's modulus of a rectangular bar from its
//! first free-free flexural frequency. The standard's closed form, kept as an independent check
//! of the calibrated beam model.

/// Correction factor `T1` for the fundamental flexural mode of a rectangular bar (thickness
/// `t`, length `L`, Poisson ratio `nu`), ASTM E1876 equation for `T1`.
pub fn t1(t_over_l: f64, nu: f64) -> f64 {
    let r2 = t_over_l * t_over_l;
    let r4 = r2 * r2;
    1.0 + 6.585 * (1.0 + 0.0752 * nu + 0.8109 * nu * nu) * r2
        - 0.868 * r4
        - (8.340 * (1.0 + 0.2023 * nu + 2.173 * nu * nu) * r4)
            / (1.0 + 6.338 * (1.0 + 0.1408 * nu + 1.536 * nu * nu) * r2)
}

/// Dynamic Young's modulus in pascals: `E = 0.9465 (m f^2 / b) (L^3 / t^3) T1`, mass in grams,
/// dimensions in millimetres, frequency in hertz (the standard's units).
pub fn flexural_modulus_pa(
    mass_g: f64,
    length_mm: f64,
    width_mm: f64,
    thickness_mm: f64,
    f_hz: f64,
    nu: f64,
) -> f64 {
    0.9465
        * (mass_g * f_hz * f_hz / width_mm)
        * (length_mm / thickness_mm).powi(3)
        * t1(thickness_mm / length_mm, nu)
}
