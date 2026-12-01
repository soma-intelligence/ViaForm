//! Physical constants (CODATA, SI) and unit helpers.

/// Speed of light in vacuum, m/s.
pub const C0: f64 = 299_792_458.0;
/// Speed of light in mm/ps.
pub const C_MM_PER_PS: f64 = C0 * 1e3 / 1e12;
/// Vacuum permittivity, F/m.
pub const EPS0: f64 = 8.854_187_812_8e-12;
/// Vacuum permeability, H/m.
pub const MU0: f64 = 1.256_637_062_12e-6;
/// Free-space wave impedance, ohm.
pub const ETA0: f64 = 376.730_313_668;
/// One nanometre in millimetres.
pub const NM: f64 = 1e-6;

/// Propagation delay in ps/mm for an effective permittivity.
pub fn delay_ps_per_mm(eps_eff: f64) -> f64 {
    eps_eff.sqrt() / C_MM_PER_PS
}

/// Round a millimetre value to the nearest whole nanometre (the PCB engine's grid).
pub fn snap_nm(v_mm: f64) -> f64 {
    (v_mm * 1e6).round() / 1e6
}
