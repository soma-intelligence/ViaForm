//! Complete elliptic integral of the first kind by the arithmetic-geometric mean
//! (Abramowitz and Stegun, Handbook of Mathematical Functions, 17.6). Takes the modulus `k`
//! and its complement `k' = sqrt(1 - k^2)` separately so ratios stay accurate near 0 and 1.

use std::f64::consts::PI;

fn agm(mut a: f64, mut b: f64) -> f64 {
    for _ in 0..60 {
        let an = 0.5 * (a + b);
        let bn = (a * b).sqrt();
        a = an;
        b = bn;
        if (a - b).abs() <= 1e-16 * a {
            break;
        }
    }
    0.5 * (a + b)
}

/// K(k), given k' (the complement of the modulus): K = pi / (2 agm(1, k')).
pub fn k_of_complement(kp: f64) -> f64 {
    PI / (2.0 * agm(1.0, kp))
}

/// K(k) / K(k'), given k and k'.
pub fn k_ratio(k: f64, kp: f64) -> f64 {
    k_of_complement(kp) / k_of_complement(k)
}

/// K(k) / K(k') from k alone (k in (0, 1)).
pub fn k_ratio_k(k: f64) -> f64 {
    let kp = ((1.0 - k) * (1.0 + k)).sqrt();
    k_ratio(k, kp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        // K(0) = pi/2; K(1/sqrt 2) = 1.854074677 (A&S table 17.1).
        assert!((k_of_complement(1.0) - PI / 2.0).abs() < 1e-14);
        let s = std::f64::consts::FRAC_1_SQRT_2;
        assert!((k_of_complement(s) - 1.854_074_677_301_372).abs() < 1e-12);
        assert!((k_ratio(s, s) - 1.0).abs() < 1e-14);
    }
}
