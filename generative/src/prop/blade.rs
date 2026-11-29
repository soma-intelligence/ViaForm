//! Blade and rotor parametrisation: Bezier chord and twist laws, stations for blade element
//! momentum, tip sweep and rake, and blade azimuths (even or modulated, always balanced).
//!
//! SI inside (m, rad). `Blade::twist` is a Bezier in degrees (design sheet convention) and
//! `Station::twist` is already in radians.

use super::polar::PolarSet;
use std::f64::consts::PI;

/// Cubic Bezier in one variable, given by its four control values (Bernstein form).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bezier4(pub [f64; 4]);

impl Bezier4 {
    /// Value at t in [0, 1] (t is clamped).
    pub fn at(&self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        let p = &self.0;
        u * u * u * p[0] + 3.0 * u * u * t * p[1] + 3.0 * u * t * t * p[2] + t * t * t * p[3]
    }

    /// Least squares fit of the four control values to samples `(t, value)`.
    /// With four samples at distinct t this is exact interpolation.
    pub fn fit(samples: &[(f64, f64)]) -> Bezier4 {
        let basis = |t: f64| {
            let u = 1.0 - t;
            [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t]
        };
        // Normal equations (A^T A) p = A^T y, solved by Gaussian elimination with pivoting.
        let mut m = [[0.0f64; 5]; 4];
        for &(t, y) in samples {
            let b = basis(t);
            for i in 0..4 {
                for j in 0..4 {
                    m[i][j] += b[i] * b[j];
                }
                m[i][4] += b[i] * y;
            }
        }
        for c in 0..4 {
            let mut piv = c;
            for r in c + 1..4 {
                if m[r][c].abs() > m[piv][c].abs() {
                    piv = r;
                }
            }
            m.swap(c, piv);
            for r in c + 1..4 {
                let f = m[r][c] / m[c][c];
                for k in c..5 {
                    m[r][k] -= f * m[c][k];
                }
            }
        }
        let mut p = [0.0f64; 4];
        for i in (0..4).rev() {
            let mut s = m[i][4];
            for j in i + 1..4 {
                s -= m[i][j] * p[j];
            }
            p[i] = s / m[i][i];
        }
        Bezier4(p)
    }
}

/// One blade.
#[derive(Clone, Debug)]
pub struct Blade {
    /// Tip radius R in m.
    pub radius: f64,
    /// Hub radius rh in m (blade root).
    pub hub_radius: f64,
    /// c/R as a function of t = (r - rh) / (R - rh).
    pub chord: Bezier4,
    /// Twist in degrees as a function of the same t.
    pub twist: Bezier4,
    /// Airfoil index at the root region (position in `PolarSet::names()`).
    pub airfoil_root: usize,
    /// Airfoil index at the tip region.
    pub airfoil_tip: usize,
    /// Thickness ratio t/c at the root.
    pub tc_root: f64,
    /// Thickness ratio t/c at the tip.
    pub tc_tip: f64,
    /// Radial position r/R where sweep and rake start.
    pub tip_start: f64,
    /// Quarter chord line sweep angle at the tip, degrees.
    pub sweep_deg: f64,
    /// Rake (z offset) at the tip, m.
    pub rake: f64,
}

/// One radial station of a blade, as used by blade element momentum.
#[derive(Clone, Copy, Debug)]
pub struct Station {
    /// Radius in m.
    pub r: f64,
    /// Radial width of the element in m.
    pub dr: f64,
    /// Chord in m.
    pub chord: f64,
    /// Twist in radians.
    pub twist: f64,
    /// (root airfoil index, tip airfoil index, weight toward the tip airfoil, 0 to 1).
    pub airfoil: (usize, usize, f64),
    /// Thickness ratio t/c.
    pub tc: f64,
    /// Quarter chord sweep offset in m.
    pub x_qc: f64,
    /// Rake offset in m.
    pub z: f64,
}

/// Airfoil blend ramp, in r/R: weight 0 below `BLEND_START`, 1 above `BLEND_END`, smoothstep
/// in between (3s^2 - 2s^3), so the root airfoil rules the inboard part and the tip airfoil
/// the outer part.
const BLEND_START: f64 = 0.4;
const BLEND_END: f64 = 0.8;

fn smoothstep(s: f64) -> f64 {
    let s = s.clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

impl Blade {
    /// Stations from hub to tip, cosine spaced toward the tip. Element boundaries sit at
    /// s_j = sin(pi/2 * j/n), so elements get thinner near the tip; each station sits at the
    /// middle of its element and the dr sum to R - rh exactly.
    pub fn stations(&self, n: usize) -> Vec<Station> {
        let span = self.radius - self.hub_radius;
        let bound = |j: usize| (0.5 * PI * j as f64 / n as f64).sin();
        let tan_sw = self.sweep_deg.to_radians().tan();
        (0..n)
            .map(|i| {
                let (s0, s1) = (bound(i), bound(i + 1));
                let t = 0.5 * (s0 + s1);
                let r = self.hub_radius + t * span;
                let x = r / self.radius;
                // Sweep law: past tip_start, with s in 0..1 along the outer span L = R (1 - tip_start),
                // x_qc = L tan(sweep) s^2 / 2. Zero offset and slope at tip_start, slope tan(sweep) at the tip.
                // Rake: z = rake * smoothstep(s).
                let (x_qc, z) = if x > self.tip_start && self.tip_start < 1.0 {
                    let l = self.radius * (1.0 - self.tip_start);
                    let s = (x - self.tip_start) / (1.0 - self.tip_start);
                    (0.5 * l * tan_sw * s * s, self.rake * smoothstep(s))
                } else {
                    (0.0, 0.0)
                };
                Station {
                    r,
                    dr: (s1 - s0) * span,
                    chord: self.chord.at(t) * self.radius,
                    twist: self.twist.at(t).to_radians(),
                    airfoil: (
                        self.airfoil_root,
                        self.airfoil_tip,
                        smoothstep((x - BLEND_START) / (BLEND_END - BLEND_START)),
                    ),
                    tc: self.tc_root + (self.tc_tip - self.tc_root) * t,
                    x_qc,
                    z,
                }
            })
            .collect()
    }

    /// Chord at the root in m.
    pub fn root_chord(&self) -> f64 {
        self.chord.at(0.0) * self.radius
    }
}

/// A rotor: one blade shape repeated at the given azimuths.
#[derive(Clone, Debug)]
pub struct Rotor {
    pub blade: Blade,
    /// Blade azimuths in radians, length = blade count.
    pub azimuths: Vec<f64>,
}

impl Rotor {
    pub fn stations(&self, n: usize) -> Vec<Station> {
        self.blade.stations(n)
    }

    pub fn blade_count(&self) -> usize {
        self.azimuths.len()
    }

    /// |sum of unit vectors at the blade azimuths| / B. Identical blades are statically
    /// balanced when this is 0.
    pub fn imbalance(&self) -> f64 {
        let (sx, sy) = self
            .azimuths
            .iter()
            .fold((0.0, 0.0), |(x, y), a| (x + a.cos(), y + a.sin()));
        sx.hypot(sy) / self.azimuths.len().max(1) as f64
    }

    /// Sum of root chords minus hub circumference (2 pi rh), in m. Above 0 the blade roots
    /// overlap around the hub.
    pub fn hub_overlap(&self) -> f64 {
        self.blade_count() as f64 * self.blade.root_chord() - 2.0 * PI * self.blade.hub_radius
    }
}

/// Evenly spaced azimuths 2 pi k / b.
pub fn even_azimuths(b: usize) -> Vec<f64> {
    (0..b).map(|k| 2.0 * PI * k as f64 / b as f64).collect()
}

/// Azimuths with uneven spacing for noise spreading, still statically balanced.
///
/// Identical blades cannot be balanced with uneven spacing for b <= 3 (three unit vectors sum
/// to zero only at 120 degrees, two only at 180), so those return even spacing. For b >= 4
/// the angles are psi_k = 2 pi k / b + amplitude * sin(2 pi k / b) (first harmonic of the
/// Dobrzynski 1993 sinusoidal modulation; m = 1 is used because m = 2 vanishes at b = 4),
/// `amplitude` in radians. Then psi_1 and psi_2 are moved by Newton iteration so the unit
/// vectors sum to zero to 1e-12. If the result is not monotonic or any gap falls below half
/// the even gap, even spacing is returned instead.
pub fn modulated_azimuths(b: usize, amplitude: f64) -> Vec<f64> {
    if b <= 3 || amplitude == 0.0 {
        return even_azimuths(b);
    }
    let mut psi: Vec<f64> = (0..b)
        .map(|k| {
            let a = 2.0 * PI * k as f64 / b as f64;
            a + amplitude * a.sin()
        })
        .collect();
    let (ia, ic) = (1usize, 2usize);
    let mut ok = false;
    for _ in 0..50 {
        let (mut fx, mut fy) = (0.0, 0.0);
        for p in &psi {
            fx += p.cos();
            fy += p.sin();
        }
        if fx.hypot(fy) < 1e-14 {
            ok = true;
            break;
        }
        let (a, c) = (psi[ia], psi[ic]);
        // J = [[-sin a, -sin c], [cos a, cos c]], det = sin(c - a).
        let det = (c - a).sin();
        if det.abs() < 1e-9 {
            break;
        }
        // Solve J d = -F.
        let (rx, ry) = (-fx, -fy);
        let d_a = (rx * c.cos() + c.sin() * ry) / det;
        let d_c = (-a.cos() * rx - a.sin() * ry) / det;
        psi[ia] += d_a;
        psi[ic] += d_c;
    }
    let even_gap = 2.0 * PI / b as f64;
    let mut valid = ok;
    for k in 0..b {
        let next = if k + 1 < b { psi[k + 1] } else { psi[0] + 2.0 * PI };
        if next - psi[k] < 0.5 * even_gap {
            valid = false;
        }
    }
    if valid { psi } else { even_azimuths(b) }
}

/// Gemfan 51466 3 blade 5.1 x 4.66 in: D 0.1318 m, pitch 0.1184 m, Clark Y, hub 13 mm across.
/// The chord law is ESTIMATED (c/R 0.16 at r/R 0.3, peak 0.19 at 0.5, 0.08 at the tip, 0.12
/// at the root), not measured. Twist is a cubic fit to atan(p / (2 pi r)) in degrees.
/// Takes the polar set to look up the Clark Y index by name; Err if it is missing.
pub fn gemfan_51466(polars: &PolarSet) -> Result<Rotor, String> {
    let clark = polars
        .names()
        .iter()
        .position(|n| n.to_lowercase().replace([' ', '-', '_'], "") == "clarky")
        .ok_or_else(|| "Clark Y not in polar set".to_string())?;
    let radius = 0.1318 / 2.0;
    let rh = 0.0065;
    let pitch = 0.1184;
    let t_of = |x: f64| (x * radius - rh) / (radius - rh);
    let chord = Bezier4::fit(&[(0.0, 0.12), (t_of(0.3), 0.16), (t_of(0.5), 0.19), (1.0, 0.08)]);
    let twist_samples: Vec<(f64, f64)> = (0..=40)
        .map(|i| {
            let t = i as f64 / 40.0;
            let r = rh + t * (radius - rh);
            (t, (pitch / (2.0 * PI * r)).atan().to_degrees())
        })
        .collect();
    let twist = Bezier4::fit(&twist_samples);
    Ok(Rotor {
        blade: Blade {
            radius,
            hub_radius: rh,
            chord,
            twist,
            airfoil_root: clark,
            airfoil_tip: clark,
            tc_root: 0.12,
            tc_tip: 0.12,
            tip_start: 0.85,
            sweep_deg: 0.0,
            rake: 0.0,
        },
        azimuths: even_azimuths(3),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_blade(c_root: f64) -> Blade {
        Blade {
            radius: 0.066,
            hub_radius: 0.0065,
            chord: Bezier4([c_root, 0.2, 0.15, 0.08]),
            twist: Bezier4([60.0, 35.0, 25.0, 15.0]),
            airfoil_root: 0,
            airfoil_tip: 1,
            tc_root: 0.14,
            tc_tip: 0.08,
            tip_start: 0.8,
            sweep_deg: 20.0,
            rake: 0.002,
        }
    }

    fn rotor_with(b: usize, c_root: f64, az: Vec<f64>) -> Rotor {
        let _ = b;
        Rotor { blade: test_blade(c_root), azimuths: az }
    }

    fn flat_coeffs() -> super::super::polar::Coeffs {
        super::super::polar::Coeffs { cl: 0.0, cd: 0.01, cm: 0.0, dstar_top: 0.0, dstar_bot: 0.0, extrapolated: false }
    }

    fn polars() -> PolarSet {
        PolarSet::from_fn(
            vec!["NACA 0012".into(), "Clark Y".into()],
            &[1e4, 1e5, 1e6],
            &[-0.5, 0.0, 0.5],
            |_, _, _| flat_coeffs(),
        )
    }

    #[test]
    fn stations_cover_hub_to_tip() {
        let r = rotor_with(3, 0.12, even_azimuths(3));
        for n in [1, 5, 40] {
            let st = r.stations(n);
            assert_eq!(st.len(), n);
            let sum: f64 = st.iter().map(|s| s.dr).sum();
            assert!((sum - (r.blade.radius - r.blade.hub_radius)).abs() < 1e-9);
            assert!(st.windows(2).all(|w| w[1].r > w[0].r));
            assert!(st[0].dr > st[n - 1].dr || n == 1);
        }
        let st = r.stations(20);
        assert!(st[0].airfoil.2 < 1e-6 && st[19].airfoil.2 > 0.99);
        assert_eq!(st[0].x_qc, 0.0);
        assert!(st[19].x_qc > 0.0 && st[19].z > 0.0);
    }

    #[test]
    fn pitch_matches_51466() {
        let rotor = gemfan_51466(&polars()).unwrap();
        let b = &rotor.blade;
        let r = 0.75 * b.radius;
        let t = (r - b.hub_radius) / (b.radius - b.hub_radius);
        let pitch = 2.0 * PI * r * b.twist.at(t).to_radians().tan();
        assert!((pitch - 0.1184).abs() / 0.1184 < 0.01, "pitch {pitch}");
        assert_eq!(rotor.blade_count(), 3);
        assert_eq!(rotor.blade.airfoil_root, 1);
        assert!(gemfan_51466(&PolarSet::from_fn(vec!["X".into()], &[1e4, 1e5], &[0.0, 0.1], |_, _, _| {
            flat_coeffs()
        }))
        .is_err());
    }

    #[test]
    fn even_and_modulated_are_balanced() {
        for b in 2..=6 {
            assert!(rotor_with(b, 0.1, even_azimuths(b)).imbalance() < 1e-9);
            for i in 0..=6 {
                let amp = 0.05 * i as f64;
                let az = modulated_azimuths(b, amp);
                assert_eq!(az.len(), b);
                assert!(rotor_with(b, 0.1, az.clone()).imbalance() < 1e-9, "b {b} amp {amp}");
                let gap = 2.0 * PI / b as f64;
                for k in 0..b {
                    let next = if k + 1 < b { az[k + 1] } else { az[0] + 2.0 * PI };
                    assert!(next - az[k] >= 0.5 * gap - 1e-12);
                }
            }
        }
        // b >= 4 really is uneven.
        let az = modulated_azimuths(5, 0.2);
        assert!((az[1] - 2.0 * PI / 5.0).abs() > 1e-3 || (az[2] - 4.0 * PI / 5.0).abs() > 1e-3);
    }

    #[test]
    fn six_wide_blades_overlap_at_hub() {
        let wide = rotor_with(6, 0.3 * 0.066, even_azimuths(6));
        // chord Bezier is c/R, so give c/R 0.3 at the root
        let mut r = wide;
        r.blade.chord = Bezier4([0.3, 0.3, 0.2, 0.1]);
        assert!(r.hub_overlap() > 0.0);
        let g = gemfan_51466(&polars()).unwrap();
        assert!(g.hub_overlap() < 0.0);
    }
}
