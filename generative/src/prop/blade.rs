//! Blade and rotor parametrisation: Bezier chord and twist laws, stations for blade element
//! momentum, tip sweep and rake, and blade azimuths (even or modulated, always balanced).
//!
//! SI inside (m, rad). `Blade::twist` is a Bezier in degrees (design sheet convention) and
//! `Station::twist` is already in radians.

use super::bemt::BemtOptions;
use super::motor::{full_throttle, Motor, Supply};
use super::polar::PolarSet;
use super::Air;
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
    /// Hub thickening (ruling R12): t/c at the hub radius. From there t/c ramps with a
    /// smoothstep down to the airfoil t/c at r/R = `hub_ramp_end`. Zero (or anything below the
    /// airfoil t/c) switches it off. `Blade::DEFAULT_TC_HUB` is the design default.
    ///
    /// Only the geometry (`Station::tc`: structure, loft, thickness noise) sees the thick root.
    /// BEMT keeps the polar of the plain airfoil, so the drag of the thick root is
    /// underestimated (the root sees little dynamic pressure, so the thrust and power error is
    /// small, but it is not zero).
    pub tc_hub: f64,
    /// Chord floor at the hub radius in m, blending back to the Bezier chord by r/R =
    /// `hub_ramp_end`. Zero switches it off. `Blade::DEFAULT_ROOT_CHORD_MIN` is the default.
    pub root_chord_min: f64,
    /// r/R where the hub thickening and the root chord floor have faded out (ruling R14: an
    /// optimiser variable in [0.30, 0.50]). `HUB_BLEND_END` (0.30) is the default and what every
    /// fixed blade (51466, validation props, tests) uses.
    pub hub_ramp_end: f64,
    /// Radial position r/R where sweep and rake start.
    pub tip_start: f64,
    /// Quarter chord line sweep angle at the tip, degrees.
    pub sweep_deg: f64,
    /// Rake (z offset) at the tip, m.
    pub rake: f64,
    /// Measured geometry `(r/R, c/R, beta deg)`, r/R strictly increasing. When present it
    /// replaces `chord` and `twist` in `stations` and `root_chord` (linear interpolation in
    /// r/R, end values held outside the table). Used for validation against measured props,
    /// where a cubic Bezier is not close enough; `chord` and `twist` then hold a least squares
    /// fit to the same table for code that reads the laws directly. `None` for designed blades.
    pub table: Option<Vec<(f64, f64, f64)>>,
}

/// Linear interpolation in a `(x, c, beta)` table at x, end values held outside.
fn table_at(table: &[(f64, f64, f64)], x: f64) -> (f64, f64) {
    let (first, last) = (table[0], table[table.len() - 1]);
    if x <= first.0 {
        return (first.1, first.2);
    }
    if x >= last.0 {
        return (last.1, last.2);
    }
    let k = table.windows(2).position(|w| x <= w[1].0).unwrap_or(table.len() - 2);
    let (a, b) = (table[k], table[k + 1]);
    let w = (x - a.0) / (b.0 - a.0);
    (a.1 + w * (b.1 - a.1), a.2 + w * (b.2 - a.2))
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

/// Places a section point in the rotor frame `(t, z)`: t tangential (the direction of
/// rotation), z out of the plane (the thrust direction). `(x, y)` are in chord units, x from
/// the leading edge toward the trailing edge, y the airfoil height already scaled to the
/// station t/c; the origin is the leading edge. The leading edge leads in the direction of
/// rotation and sits higher than the trailing edge for a positive pitch `twist` (rad), so the
/// chord direction (leading edge to trailing edge) is (-cos beta, -sin beta) and the
/// upper-surface normal is (-sin beta, cos beta). The structure check and the loft share it.
pub(crate) fn section_point(chord: f64, twist: f64, x: f64, y: f64) -> (f64, f64) {
    let (sb, cb) = twist.sin_cos();
    let (xc, yc) = (x * chord, y * chord);
    (-xc * cb - yc * sb, -xc * sb + yc * cb)
}

/// Default r/R where the hub thickening and the root chord floor have faded out
/// (`Blade::hub_ramp_end`).
pub const HUB_BLEND_END: f64 = 0.30;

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
    /// Default t/c at the hub radius (real props thicken strongly toward the hub).
    pub const DEFAULT_TC_HUB: f64 = 0.40;
    /// Default chord floor at the hub radius, m.
    pub const DEFAULT_ROOT_CHORD_MIN: f64 = 6.0e-3;

    /// Weight of the hub effects at r/R = x: 1 at the hub radius, 0 from `hub_ramp_end` on,
    /// smoothstep in between.
    fn hub_weight(&self, x: f64) -> f64 {
        let x_h = self.hub_radius / self.radius;
        if self.hub_ramp_end <= x_h {
            return 0.0;
        }
        1.0 - smoothstep((x - x_h) / (self.hub_ramp_end - x_h))
    }

    /// Chord floor lift in m at r/R = x, given the unfloored chord at the hub radius.
    fn chord_lift(&self, x: f64, c_hub: f64) -> f64 {
        (self.root_chord_min - c_hub).max(0.0) * self.hub_weight(x)
    }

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
                let (c_r, twist_deg) = match &self.table {
                    Some(tab) => table_at(tab, x),
                    None => (self.chord.at(t), self.twist.at(t)),
                };
                let chord = c_r * self.radius + self.chord_lift(x, self.unfloored_root_chord());
                let tc_air = self.tc_root + (self.tc_tip - self.tc_root) * t;
                let tc = tc_air + (self.tc_hub - tc_air).max(0.0) * self.hub_weight(x);
                Station {
                    r,
                    dr: (s1 - s0) * span,
                    chord,
                    twist: twist_deg.to_radians(),
                    airfoil: (
                        self.airfoil_root,
                        self.airfoil_tip,
                        smoothstep((x - BLEND_START) / (BLEND_END - BLEND_START)),
                    ),
                    tc,
                    x_qc,
                    z,
                }
            })
            .collect()
    }

    /// Chord at the root in m.
    pub fn root_chord(&self) -> f64 {
        let c = self.unfloored_root_chord();
        c + self.chord_lift(self.hub_radius / self.radius, c)
    }

    /// Chord at the hub radius before the root chord floor, m.
    fn unfloored_root_chord(&self) -> f64 {
        match &self.table {
            Some(tab) => table_at(tab, self.hub_radius / self.radius).0 * self.radius,
            None => self.chord.at(0.0) * self.radius,
        }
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
    /// The single entry point for blade element stations (Bezier laws, or the measured table
    /// when `blade.table` is set).
    pub fn stations(&self, n: usize) -> Vec<Station> {
        self.blade.stations(n)
    }

    /// Rotor from a measured geometry table `(r/R, c/R, beta deg)` (UIUC Propeller Data Site
    /// format): `blades` evenly spaced blades, one airfoil (index in `PolarSet::names()`) over
    /// the whole span, t/c 0.12, no sweep or rake. Stations interpolate the table linearly
    /// (`Blade::table`); the Bezier laws are a least squares fit kept for reference only.
    pub fn from_table(radius: f64, hub_radius: f64, blades: usize, table: &[(f64, f64, f64)], airfoil: usize) -> Rotor {
        let t_of = |x: f64| ((x * radius - hub_radius) / (radius - hub_radius)).clamp(0.0, 1.0);
        let chord = Bezier4::fit(&table.iter().map(|p| (t_of(p.0), p.1)).collect::<Vec<_>>());
        let twist = Bezier4::fit(&table.iter().map(|p| (t_of(p.0), p.2)).collect::<Vec<_>>());
        Rotor {
            blade: Blade {
                radius,
                hub_radius,
                chord,
                twist,
                airfoil_root: airfoil,
                airfoil_tip: airfoil,
                tc_root: 0.12,
                tc_tip: 0.12,
                tc_hub: 0.0,
                root_chord_min: 0.0,
                hub_ramp_end: HUB_BLEND_END,
                tip_start: 1.0,
                sweep_deg: 0.0,
                rake: 0.0,
                table: Some(table.to_vec()),
            },
            azimuths: even_azimuths(blades),
        }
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
            tc_hub: Blade::DEFAULT_TC_HUB,
            root_chord_min: Blade::DEFAULT_ROOT_CHORD_MIN,
            hub_ramp_end: HUB_BLEND_END,
            tip_start: 0.85,
            sweep_deg: 0.0,
            rake: 0.0,
            table: None,
        },
        azimuths: even_azimuths(3),
    })
}

/// iFlight bench point of the Gemfan 51466 on the XING2 2306 1755KV at 24 V, 100 % throttle:
/// 1651 g thrust, 36.21 A, 869 W battery power.
pub const REF_51466_THRUST_N: f64 = 1.651 * 9.80665;
/// Battery power at the reference point, W.
pub const REF_51466_POWER_W: f64 = 869.0;
/// Battery current at the reference point, A.
pub const REF_51466_CURRENT_A: f64 = 36.21;

/// Result of `gemfan_51466_identified`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Identification {
    /// Factor on the whole chord law (0.5 to 1.5).
    pub chord_scale: f64,
    /// Angle added to the whole twist law, degrees (-6 to +6).
    pub pitch_offset_deg: f64,
    /// thrust / 16.19 N - 1 at the identified geometry.
    pub thrust_err: f64,
    /// battery power / 869 W - 1 at the identified geometry.
    pub power_err: f64,
    /// Predicted battery current, A (measured 36.21 A). On `Supply::Fixed` this is battery power
    /// over 24 V, so once the power matches it matches too: a consistency check of the
    /// iFlight table (869 W = 24 V x 36.21 A), not an independent check of the motor model.
    pub current: f64,
}

/// `gemfan_51466` with the chord law scaled by `s` and `dbeta` degrees added to the twist.
/// Bernstein weights sum to one, so scaling or shifting the control values scales or shifts
/// the whole law.
fn scaled_51466(base: &Rotor, s: f64, dbeta: f64) -> Rotor {
    let mut r = base.clone();
    r.blade.chord = Bezier4(base.blade.chord.0.map(|c| c * s));
    r.blade.twist = Bezier4(base.blade.twist.0.map(|b| b + dbeta));
    r
}

/// Gemfan 51466 with geometry IDENTIFIED from the measured point, not measured: starting from
/// `gemfan_51466`, finds a chord scale s in [0.5, 1.5] and a pitch offset dbeta in [-6, +6] deg
/// so the full throttle point at `Supply::Fixed(24.0)` gives 16.19 N thrust and 869 W battery
/// power (two equations, two unknowns). The polars are not touched; s and dbeta absorb every
/// error of the model at that point (estimated chord law, airfoil, polar bias, motor model).
///
/// Method: Newton on the relative residuals (T / T_ref - 1, P / P_ref - 1) with a forward
/// difference Jacobian (steps 1e-4 in s, 1e-3 deg in dbeta), each step clipped to the box and
/// halved until the residual norm drops. Stops at a norm below 1e-6 or after 40 iterations.
/// If the box holds no exact solution the result is the best least squares point found, with
/// its residuals in `Identification` (the caller decides; the ranges are never widened).
pub fn gemfan_51466_identified(polars: &PolarSet, motor: &Motor, air: &Air, o: &BemtOptions) -> Result<(Rotor, Identification), String> {
    let base = gemfan_51466(polars)?;
    let supply = Supply::Fixed(24.0);
    let (s_lo, s_hi, b_lo, b_hi) = (0.5, 1.5, -6.0, 6.0);
    let eval = |s: f64, db: f64| -> Result<(f64, f64, f64), String> {
        let op = full_throttle(&scaled_51466(&base, s, db), polars, motor, &supply, air, o)?;
        Ok((op.perf.thrust / REF_51466_THRUST_N - 1.0, op.elec_power / REF_51466_POWER_W - 1.0, op.current))
    };
    let norm = |r: (f64, f64, f64)| r.0.hypot(r.1);
    let (mut s, mut db) = (1.0, 0.0);
    let mut res = eval(s, db)?;
    for _ in 0..40 {
        if norm(res) < 1e-6 {
            break;
        }
        let (hs, hb) = (1e-4, 1e-3);
        let rs = eval(s + hs, db)?;
        let rb = eval(s, db + hb)?;
        let j = [[(rs.0 - res.0) / hs, (rb.0 - res.0) / hb], [(rs.1 - res.1) / hs, (rb.1 - res.1) / hb]];
        let det = j[0][0] * j[1][1] - j[0][1] * j[1][0];
        if !(det.is_finite() && det.abs() > 1e-14) {
            break;
        }
        let ds = -(j[1][1] * res.0 - j[0][1] * res.1) / det;
        let dd = -(-j[1][0] * res.0 + j[0][0] * res.1) / det;
        let mut lambda = 1.0;
        let mut moved = false;
        for _ in 0..20 {
            let (sn, dn) = ((s + lambda * ds).clamp(s_lo, s_hi), (db + lambda * dd).clamp(b_lo, b_hi));
            if let Ok(rn) = eval(sn, dn) {
                if norm(rn) < norm(res) {
                    s = sn;
                    db = dn;
                    res = rn;
                    moved = true;
                    break;
                }
            }
            lambda *= 0.5;
        }
        if !moved {
            break;
        }
    }
    let id = Identification { chord_scale: s, pitch_offset_deg: db, thrust_err: res.0, power_err: res.1, current: res.2 };
    Ok((scaled_51466(&base, s, db), id))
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
            tc_hub: 0.0,
            root_chord_min: 0.0,
            hub_ramp_end: HUB_BLEND_END,
            tip_start: 0.8,
            sweep_deg: 20.0,
            rake: 0.002,
            table: None,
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
    fn hub_thickening_and_chord_floor() {
        let mut b = test_blade(0.04);
        b.tc_hub = Blade::DEFAULT_TC_HUB;
        b.root_chord_min = Blade::DEFAULT_ROOT_CHORD_MIN;
        let plain = test_blade(0.04);
        let (st, st0) = (b.stations(60), plain.stations(60));
        // Thick and wide at the hub, back to the plain blade from r/R = 0.30 on, monotone between.
        assert!(st[0].tc > 0.38 && st[0].chord >= 0.0059, "{} {}", st[0].tc, st[0].chord);
        assert!(b.root_chord() >= Blade::DEFAULT_ROOT_CHORD_MIN - 1e-12);
        for (a, p) in st.iter().zip(&st0) {
            if a.r / b.radius >= HUB_BLEND_END {
                assert_eq!((a.tc, a.chord), (p.tc, p.chord));
            } else {
                assert!(a.tc >= p.tc && a.chord >= p.chord);
            }
        }
        assert!(st.windows(2).take_while(|w| w[1].r / b.radius < HUB_BLEND_END).all(|w| w[1].tc <= w[0].tc + 1e-12));
    }

    #[test]
    fn hub_ramp_end_moves_the_blend() {
        // R14: a later ramp end keeps the root thicker and wider further out, and ends exactly there.
        let mut b = test_blade(0.04);
        b.tc_hub = Blade::DEFAULT_TC_HUB;
        b.root_chord_min = Blade::DEFAULT_ROOT_CHORD_MIN;
        let mut late = b.clone();
        late.hub_ramp_end = 0.45;
        let plain = test_blade(0.04);
        let (st, sl, s0) = (b.stations(80), late.stations(80), plain.stations(80));
        for ((a, l), p) in st.iter().zip(&sl).zip(&s0) {
            let x = a.r / b.radius;
            if x >= 0.45 {
                assert_eq!((l.tc, l.chord), (p.tc, p.chord));
            } else if x > HUB_BLEND_END {
                assert_eq!((a.tc, a.chord), (p.tc, p.chord));
                assert!(l.tc > p.tc, "r/R {x}");
            } else {
                assert!(l.tc >= a.tc - 1e-12 && l.chord >= a.chord - 1e-12);
            }
        }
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
    fn from_table_interpolates_measured_geometry() {
        // r/R, c/R, beta deg: a short made-up table, only the interpolation is under test.
        let table = [(0.2, 0.25, 30.0), (0.6, 0.20, 20.0), (1.0, 0.05, 10.0)];
        let radius = 0.0635;
        let rotor = Rotor::from_table(radius, 0.2 * radius, 2, &table, 1);
        assert_eq!(rotor.blade_count(), 2);
        assert!(rotor.imbalance() < 1e-12);
        let st = rotor.stations(30);
        let sum: f64 = st.iter().map(|s| s.dr).sum();
        assert!((sum - 0.8 * radius).abs() < 1e-12);
        for s in &st {
            let x = s.r / radius;
            let (c, b) = if x <= 0.6 {
                let w = (x - 0.2) / 0.4;
                (0.25 + w * (0.20 - 0.25), 30.0 + w * (20.0 - 30.0))
            } else {
                let w = (x - 0.6) / 0.4;
                (0.20 + w * (0.05 - 0.20), 20.0 + w * (10.0 - 20.0))
            };
            assert!((s.chord - c * radius).abs() < 1e-12, "chord at r/R {x}");
            assert!((s.twist - b.to_radians()).abs() < 1e-12, "twist at r/R {x}");
            assert_eq!(s.airfoil, (1, 1, s.airfoil.2));
            assert_eq!((s.x_qc, s.z), (0.0, 0.0));
        }
        assert!((rotor.blade.root_chord() - 0.25 * radius).abs() < 1e-12);
        // Outside the table the end values hold (no extrapolation).
        let short = Rotor::from_table(radius, 0.1 * radius, 2, &table, 0);
        assert!((short.stations(40)[0].chord - 0.25 * radius).abs() < 1e-12);
        // The Bezier path is untouched.
        assert!(gemfan_51466(&polars()).unwrap().blade.table.is_none());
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
