//! f32 helpers for `no_std` (no libm): sine and cosine, square root, wrap, clamp.
//! Accuracy is checked in the tests (sin/cos within 2e-6, sqrt within 1e-6 relative).

use core::f32::consts::{PI, TAU};

/// Wraps an angle to [-PI, PI).
pub fn wrap_pi(a: f32) -> f32 {
    let mut x = a % TAU;
    if x >= PI {
        x -= TAU;
    } else if x < -PI {
        x += TAU;
    }
    x
}

/// Sine and cosine together (one range reduction, two odd/even polynomials on [-PI/4, PI/4]).
pub fn sin_cos(a: f32) -> (f32, f32) {
    let x = wrap_pi(a);
    // Quadrant: x = q * PI/2 + r, r in [-PI/4, PI/4].
    let q = (x * (2.0 / PI) + if x >= 0.0 { 0.5 } else { -0.5 }) as i32;
    let r = x - q as f32 * (PI / 2.0);
    let r2 = r * r;
    let s = r * (1.0 + r2 * (-1.0 / 6.0 + r2 * (1.0 / 120.0 + r2 * (-1.0 / 5040.0 + r2 * (1.0 / 362_880.0)))));
    let c = 1.0 + r2 * (-0.5 + r2 * (1.0 / 24.0 + r2 * (-1.0 / 720.0 + r2 * (1.0 / 40_320.0))));
    match q.rem_euclid(4) {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

/// Square root (Newton from a bit-level guess); 0 for x <= 0.
pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1fbd_1df5);
    for _ in 0..3 {
        y = 0.5 * (y + x / y);
    }
    y
}

/// Wraps an angle to [0, TAU).
pub fn wrap_2pi(a: f32) -> f32 {
    let x = a % TAU;
    if x < 0.0 { x + TAU } else { x }
}

/// -1, 0 or 1.
pub fn sign(x: f32) -> f32 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

pub fn clamp(x: f32, lo: f32, hi: f32) -> f32 {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

pub fn abs(x: f32) -> f32 {
    if x < 0.0 { -x } else { x }
}

/// Moves `x` toward `target` by at most `step`.
pub fn approach(x: f32, target: f32, step: f32) -> f32 {
    if target > x { (x + step).min(target) } else { (x - step).max(target) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_cos_match_std() {
        let mut worst = 0.0f32;
        for i in -2000..2000 {
            let a = i as f32 * 0.01;
            let (s, c) = sin_cos(a);
            worst = worst.max((s - a.sin()).abs()).max((c - a.cos()).abs());
        }
        assert!(worst < 2e-6, "{worst}");
    }

    #[test]
    fn sqrt_matches_std() {
        for x in [1e-6f32, 0.25, 2.0, 3.0, 144.0, 1e6] {
            assert!((sqrt(x) - x.sqrt()).abs() <= 1e-6 * x.sqrt().max(1.0), "{x}");
        }
        assert_eq!(sqrt(-1.0), 0.0);
    }
}
