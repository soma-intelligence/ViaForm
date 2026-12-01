//! Tonal rotor noise by the Ffowcs Williams-Hawkings equation in the time domain (Farassat
//! formulation 1A), the compact Gutin result as its check, A-weighting (IEC 61672) and
//! atmospheric absorption (ISO 9613-1). Broadband noise by Brooks, Pope and Marcolini (1989)
//! and the combined one-third octave spectrum are in the second part of the file (see the
//! comment block above `THIRD_OCTAVE_NOMINAL`).
//!
//! Geometry. The rotor axis is +z, the thrust direction; the disc lies in the xy plane with its
//! centre at the origin. The rotor turns counter-clockwise seen from +z (positive about +z), so
//! a blade at azimuth psi has span direction e_r = (cos psi, sin psi, 0) and moves along
//! e_t = (-sin psi, cos psi, 0). Blade k sits at `rotor.azimuths[k]` at t = 0. An `Observer`
//! is at distance d from the hub centre, angle theta from +z, in the xz plane (x >= 0):
//! theta 0 on the axis ahead of the rotor, pi/2 in the disc plane, above pi/2 below the disc
//! (the downwash side). The leading edge points along +e_t; the chord line, pitched by the
//! station twist beta above the disc plane, runs from the leading edge to the trailing edge
//! along e_xi = -cos(beta) e_t - sin(beta) e_z. A positive `Station::x_qc` (sweep) moves the
//! quarter chord aft, along -e_t; `Station::z` (rake) moves it along +z.
//!
//! Loading source. Per blade and station, a compact dipole at the quarter chord point: the force
//! the blade exerts on the fluid, minus the thrust dt dr along +z plus the drag dq / r dr along
//! the direction of motion (+e_t), from `Performance::loads` (per blade, per unit span).
//!
//! Thickness source. Per station, `ThicknessModel` panels along the chord, placed on the chord
//! line (the mean surface). Each panel collapses the upper and lower surface patches onto the
//! chord line: their normal velocities add to V dt/dxi (V the blade speed along the chord at
//! that point, t(xi) the local thickness), so the panel strength is rho0 V (t_out - t_in) dr.
//! This is compact in thickness (the source sits on the chord line, not on the real surface)
//! and non-compact in chord (each panel has its own position and retarded time). Non-compact in
//! chord matters: the panel strengths sum to zero over a closed section, so a chord-compact
//! thickness source would be silent. The thickness is the airfoil `.dat` distribution scaled by
//! the station chord and by the station t/c over the file's own t/c, blended between the root and
//! tip airfoil with the station weight. In hover the strengths are steady in the blade frame, so
//! the d(v_n)/dtau term of formulation 1A is zero and only its second thickness term remains.
//!
//! Formulation 1A (Farassat 2007, NASA/TM-2007-214853, eqs. 4 and 5; Brentner and Farassat
//! 2003, Prog. Aerosp. Sci. 39), impermeable surface, with the surface integrals replaced by
//! sums over compact sources (force F on the fluid, monopole strength q = rho0 v_n dS):
//!
//! 4 pi p_T = q (r Mdot_r + c M_r - c M^2) / (r^2 (1 - M_r)^3)
//!
//! 4 pi p_L = Fdot_r / (c r (1 - M_r)^2) + (F_r - F_M) / (r^2 (1 - M_r)^2)
//!          + F_r (r Mdot_r + c M_r - c M^2) / (c r^2 (1 - M_r)^3)
//!
//! all at the retarded time tau with t = tau + |x - y(tau)| / c, solved by Newton per source and
//! observer time (g' = 1 - M_r, never zero for a subsonic source). r = |x - y|, F_r = F . r_hat,
//! F_M = F . M, M = v / c, Mdot_r = (dv/dtau / c) . r_hat, Fdot = Omega e_z x F (a force fixed
//! in the blade frame). Near and far field loading terms are both kept.
//!
//! Harmonics. One blade (azimuth 0) is computed over one revolution on `samples` equally spaced
//! observer times, and its Fourier coefficients C_m at m Omega follow by direct DFT. Blade k is
//! the same waveform shifted by psi_k / Omega, so the rotor coefficient is C_m sum_k exp(i m
//! psi_k): uneven spacing needs no special case, and even spacing cancels every shaft harmonic
//! that is not a multiple of B (`pressure_history` sums the blades directly, as a check). This
//! holds because all blades are identical and the hover loads are steady. SPL is re 20 uPa of
//! the rms of each harmonic (sqrt(2) |C_m|), floored at `SPL_FLOOR_DB` so that silent harmonics
//! (on the axis, or cancelled ones) stay finite. No absorption is applied here: at 1 m it is
//! negligible; the caller applies `absorption_db_per_m` over the distance.
//!
//! Spec section 4.4 first named Hanson's frequency-domain form. Formulation 1A is the same FW-H
//! physics in the time domain; it takes uneven spacing, sweep and rake with no special case.

use super::bemt::Performance;
use super::blade::{Rotor, Station};
use super::Air;
use std::f64::consts::{PI, SQRT_2};
use std::path::Path;

/// Reference pressure for SPL, Pa.
pub const P_REF: f64 = 20e-6;
/// Lowest SPL reported, dB. Zero pressure (an exactly silent harmonic) reads as this.
pub const SPL_FLOOR_DB: f64 = -100.0;
/// Observer-time samples over one revolution used by `tonal`.
pub const DEFAULT_SAMPLES: usize = 1024;
/// Effective radius of the Gutin check, as a fraction of the tip radius (the classical 0.8 R
/// at which the whole thrust and torque are concentrated; Gutin 1936, Marte and Kurtz 1970).
pub const GUTIN_EFFECTIVE_RADIUS: f64 = 0.8;
/// Ambient pressure for ISO 9613-1, kPa (`Air` carries no pressure; sea level).
const PA_KPA: f64 = 101.325;

/// A microphone position: distance from the hub centre (m) and angle from the +thrust axis (rad).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observer {
    pub distance: f64,
    /// rad from +z (thrust axis); pi/2 in the disc plane, above pi/2 below the disc.
    pub theta: f64,
}

impl Observer {
    /// Position in the rotor frame, in the xz plane.
    pub fn position(&self) -> [f64; 3] {
        [self.distance * self.theta.sin(), 0.0, self.distance * self.theta.cos()]
    }
}

/// One tone: harmonic m of the shaft frequency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// Frequency m Omega / (2 pi), Hz.
    pub f: f64,
    /// SPL of loading plus thickness (complex sum), dB re 20 uPa.
    pub spl: f64,
    /// SPL of the loading term alone, dB.
    pub loading: f64,
    /// SPL of the thickness term alone, dB.
    pub thickness: f64,
}

/// Chordwise thickness panels: panel boundaries in x/c (cosine spaced, finer at both edges) and,
/// per airfoil index used by the rotor, the thickness at those boundaries over its maximum.
#[derive(Clone, Debug)]
pub struct ThicknessModel {
    bounds: Vec<f64>,
    /// Every airfoil, in `PolarSet::names()` order: (file t/c, normalised thickness at
    /// `bounds`). All are loaded so one model serves any rotor built on the same polar set.
    shapes: Vec<(f64, Vec<f64>)>,
}

impl ThicknessModel {
    /// Reads every airfoil of the polar set from `<airfoils>/<name>.dat` (Selig format), so the
    /// model can be reused for any rotor on that polar set; `rotor` is only checked (its airfoil
    /// indices must be among the names). The
    /// names come from `polars.json` next to the airfoils folder (`<airfoils>/../polars.json`),
    /// in the same order as `PolarSet::names()`. `chord_pts` panels per station (at least 1).
    pub fn new(rotor: &Rotor, airfoils: &Path, chord_pts: usize) -> Result<ThicknessModel, String> {
        let polars = airfoils.parent().unwrap_or(airfoils).join("polars.json");
        let text = std::fs::read_to_string(&polars).map_err(|e| format!("thickness: cannot read {}: {e}", polars.display()))?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("thickness: {} is not JSON: {e}", polars.display()))?;
        let names: Vec<String> = v["airfoils"]
            .as_array()
            .ok_or_else(|| format!("thickness: {} has no airfoils list", polars.display()))?
            .iter()
            .map(|a| a["name"].as_str().unwrap_or("").to_string())
            .collect();
        ThicknessModel::with_names(rotor, airfoils, &names, chord_pts)
    }

    /// As `new`, with the airfoil names given (`PolarSet::names()`).
    pub fn with_names(rotor: &Rotor, airfoils: &Path, names: &[String], chord_pts: usize) -> Result<ThicknessModel, String> {
        if chord_pts == 0 {
            return Err("thickness: chord_pts must be at least 1".into());
        }
        let bounds: Vec<f64> = (0..=chord_pts).map(|j| 0.5 * (1.0 - (PI * j as f64 / chord_pts as f64).cos())).collect();
        for k in [rotor.blade.airfoil_root, rotor.blade.airfoil_tip] {
            if k >= names.len() {
                return Err(format!("thickness: rotor airfoil index {k} not among the {} names", names.len()));
            }
        }
        let mut shapes = Vec::with_capacity(names.len());
        for name in names {
            let path = airfoils.join(format!("{name}.dat"));
            let (xs, ts) = thickness_from_dat(&path)?;
            let tmax = ts.iter().cloned().fold(0.0, f64::max);
            if tmax <= 0.0 {
                return Err(format!("thickness: {} has no thickness", path.display()));
            }
            let at: Vec<f64> = bounds.iter().map(|&x| interp(&xs, &ts, x) / tmax).collect();
            shapes.push((tmax, at));
        }
        Ok(ThicknessModel { bounds, shapes })
    }

    /// No thickness source at all (loading noise only).
    pub fn none() -> ThicknessModel {
        ThicknessModel { bounds: Vec::new(), shapes: Vec::new() }
    }

    /// Panels per station (0 for `none`).
    pub fn panels(&self) -> usize {
        self.bounds.len().saturating_sub(1)
    }

    /// The file's own t/c for an airfoil index, if loaded.
    pub fn file_tc(&self, airfoil: usize) -> Option<f64> {
        self.shapes.get(airfoil).map(|s| s.0)
    }

    /// Normalised thickness (max 1) at boundary j for a blend of airfoils a and b.
    /// Panics (debug and release) when an index is not in the model: a silent zero would drop
    /// the thickness noise without notice.
    fn shape(&self, a: usize, b: usize, w: f64, j: usize) -> f64 {
        let at = |k: usize| match self.shapes.get(k) {
            Some(s) => s.1[j],
            None => panic!("ThicknessModel: airfoil index {k} not loaded ({} airfoils); build the model on the same polar set", self.shapes.len()),
        };
        (1.0 - w) * at(a) + w * at(b)
    }
}

/// Thickness distribution t(x) of a Selig `.dat` (name line, then x y from the trailing edge
/// over the top to the leading edge and back along the bottom), x normalised to 0..1 from the
/// leading edge. Returns sorted x and t = y_upper - y_lower (floored at 0).
fn thickness_from_dat(path: &Path) -> Result<(Vec<f64>, Vec<f64>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("thickness: cannot read {}: {e}", path.display()))?;
    let pts: Vec<(f64, f64)> = text
        .lines()
        .skip(1)
        .filter_map(|l| {
            let mut it = l.split_whitespace().map(|s| s.parse::<f64>());
            match (it.next(), it.next()) {
                (Some(Ok(x)), Some(Ok(y))) => Some((x, y)),
                _ => None,
            }
        })
        .collect();
    if pts.len() < 5 {
        return Err(format!("thickness: {} has too few points", path.display()));
    }
    let le = (0..pts.len()).min_by(|&i, &j| pts[i].0.total_cmp(&pts[j].0)).unwrap();
    let mut upper: Vec<(f64, f64)> = pts[..=le].to_vec();
    upper.reverse();
    let lower: Vec<(f64, f64)> = pts[le..].to_vec();
    if upper.len() < 2 || lower.len() < 2 {
        return Err(format!("thickness: {} is not in Selig order", path.display()));
    }
    let (x0, x1) = (pts[le].0, pts.iter().map(|p| p.0).fold(f64::MIN, f64::max));
    let split = |s: &[(f64, f64)]| -> (Vec<f64>, Vec<f64>) {
        let mut v: Vec<(f64, f64)> = s.iter().map(|p| ((p.0 - x0) / (x1 - x0), p.1)).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().unzip()
    };
    let (xu, yu) = split(&upper);
    let (xl, yl) = split(&lower);
    let n = 400;
    let xs: Vec<f64> = (0..=n).map(|i| 0.5 * (1.0 - (PI * i as f64 / n as f64).cos())).collect();
    let ts = xs.iter().map(|&x| (interp(&xu, &yu, x) - interp(&xl, &yl, x)).max(0.0)).collect();
    Ok((xs, ts))
}

/// Linear interpolation in sorted xs, end values held outside.
fn interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    if x <= xs[0] {
        return ys[0];
    }
    if x >= xs[xs.len() - 1] {
        return ys[ys.len() - 1];
    }
    let k = xs.partition_point(|&v| v <= x).clamp(1, xs.len() - 1);
    let (xa, xb) = (xs[k - 1], xs[k]);
    if xb <= xa {
        return ys[k];
    }
    ys[k - 1] + (x - xa) / (xb - xa) * (ys[k] - ys[k - 1])
}

/// One compact source of blade 0 at azimuth 0, in the blade frame.
#[derive(Clone, Copy)]
struct Source {
    y: [f64; 3],
    /// Force on the fluid (loading) or zero.
    f: [f64; 3],
    /// rho0 v_n dS (thickness) or zero.
    q: f64,
}

/// The sources of blade 0 at azimuth 0: one dipole per station, `thickness.panels()` monopoles.
fn sources(rotor: &Rotor, perf: &Performance, thickness: &ThicknessModel, air: &Air, omega: f64) -> Vec<Source> {
    let st = rotor.stations(perf.loads.len());
    let np = thickness.panels();
    let mut out = Vec::with_capacity(st.len() * (1 + np));
    for (s, l) in st.iter().zip(&perf.loads) {
        debug_assert!((s.r - l.r).abs() < 1e-9 * rotor.blade.radius.max(1.0), "loads and stations disagree");
        let (cb, sb) = (s.twist.cos(), s.twist.sin());
        // Blade frame at azimuth 0: e_r = x, e_t = y, e_z = z. Chord direction LE to TE.
        let e_xi = [0.0, -cb, -sb];
        let qc = [s.r, -s.x_qc, s.z];
        out.push(Source { y: qc, f: [0.0, l.dq / s.r * s.dr, -l.dt * s.dr], q: 0.0 });
        if s.tc <= 0.0 || s.chord <= 0.0 {
            continue;
        }
        let (a, b, w) = s.airfoil;
        for j in 0..np {
            let dt = s.chord * s.tc * (thickness.shape(a, b, w, j + 1) - thickness.shape(a, b, w, j));
            if dt == 0.0 {
                continue;
            }
            let xc = 0.5 * (thickness.bounds[j] + thickness.bounds[j + 1]);
            let off = (xc - 0.25) * s.chord;
            let y = [qc[0] + off * e_xi[0], qc[1] + off * e_xi[1], qc[2] + off * e_xi[2]];
            // Blade speed toward the leading edge: (Omega e_z x y) . (-e_xi).
            let v = [-omega * y[1], omega * y[0], 0.0];
            let v_le = -(v[0] * e_xi[0] + v[1] * e_xi[1] + v[2] * e_xi[2]);
            out.push(Source { y, f: [0.0; 3], q: air.rho * v_le * dt * s.dr });
        }
    }
    out
}

/// Adds the loading and thickness pressure of `src` rotated by `psi0` (blade azimuth at t = 0)
/// at observer times t_n = n T / N into `pl` and `pt`.
fn accumulate(src: &[Source], psi0: f64, omega: f64, c: f64, x: [f64; 3], pl: &mut [f64], pt: &mut [f64]) {
    let n = pl.len();
    let period = 2.0 * PI / omega;
    let inv4pi = 0.25 / PI;
    let d0 = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
    for s in src {
        let (c0, s0) = (psi0.cos(), psi0.sin());
        let y0 = [c0 * s.y[0] - s0 * s.y[1], s0 * s.y[0] + c0 * s.y[1], s.y[2]];
        let f0 = [c0 * s.f[0] - s0 * s.f[1], s0 * s.f[0] + c0 * s.f[1], s.f[2]];
        let loading = s.f != [0.0; 3];
        let mut tau = -d0 / c;
        for k in 0..n {
            let t = period * k as f64 / n as f64;
            if k == 0 {
                tau = t - d0 / c;
            } else {
                tau += period / n as f64;
            }
            // Newton on g(tau) = tau + |x - y(tau)| / c - t.
            let (mut y, mut rv, mut r, mut ca, mut sa);
            let mut it = 0;
            loop {
                (sa, ca) = (omega * tau).sin_cos();
                y = [ca * y0[0] - sa * y0[1], sa * y0[0] + ca * y0[1], y0[2]];
                rv = [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
                r = (rv[0] * rv[0] + rv[1] * rv[1] + rv[2] * rv[2]).sqrt().max(1e-12);
                let g = tau + r / c - t;
                // M_r = v . r_hat / c, v = Omega e_z x y.
                let mr = omega * (-y[1] * rv[0] + y[0] * rv[1]) / (r * c);
                let step = g / (1.0 - mr);
                tau -= step;
                it += 1;
                if step.abs() < 1e-14 * period || it >= 30 {
                    break;
                }
            }
            (sa, ca) = (omega * tau).sin_cos();
            y = [ca * y0[0] - sa * y0[1], sa * y0[0] + ca * y0[1], y0[2]];
            rv = [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
            r = (rv[0] * rv[0] + rv[1] * rv[1] + rv[2] * rv[2]).sqrt().max(1e-12);
            let rh = [rv[0] / r, rv[1] / r, rv[2] / r];
            let m = [-omega * y[1] / c, omega * y[0] / c, 0.0];
            let mdot = [-omega * omega * y[0] / c, -omega * omega * y[1] / c, 0.0];
            let mr = m[0] * rh[0] + m[1] * rh[1];
            let m2 = m[0] * m[0] + m[1] * m[1];
            let mdot_r = mdot[0] * rh[0] + mdot[1] * rh[1];
            let om = 1.0 - mr;
            let kin = r * mdot_r + c * mr - c * m2;
            if loading {
                let f = [ca * f0[0] - sa * f0[1], sa * f0[0] + ca * f0[1], f0[2]];
                let fdot = [-omega * f[1], omega * f[0], 0.0];
                let fr = f[0] * rh[0] + f[1] * rh[1] + f[2] * rh[2];
                let fm = f[0] * m[0] + f[1] * m[1];
                let fdot_r = fdot[0] * rh[0] + fdot[1] * rh[1];
                pl[k] += inv4pi
                    * (fdot_r / (c * r * om * om) + (fr - fm) / (r * r * om * om) + fr * kin / (c * r * r * om * om * om));
            }
            if s.q != 0.0 {
                pt[k] += inv4pi * s.q * kin / (r * r * om * om * om);
            }
        }
    }
}

fn omega_of(perf: &Performance) -> f64 {
    perf.rpm * PI / 30.0
}

/// Acoustic pressure (Pa) over one revolution at `samples` observer times t_n = n T / N, all
/// blades summed directly in the time domain: (loading, thickness).
pub fn pressure_history(rotor: &Rotor, perf: &Performance, thickness: &ThicknessModel, air: &Air, obs: &Observer, samples: usize) -> (Vec<f64>, Vec<f64>) {
    let omega = omega_of(perf);
    let src = sources(rotor, perf, thickness, air, omega);
    let (mut pl, mut pt) = (vec![0.0; samples], vec![0.0; samples]);
    if omega > 0.0 {
        for &psi in &rotor.azimuths {
            accumulate(&src, psi, omega, air.c, obs.position(), &mut pl, &mut pt);
        }
    }
    (pl, pt)
}

/// SPL in dB re 20 uPa of an rms pressure, floored at `SPL_FLOOR_DB`.
pub fn spl_of(p_rms: f64) -> f64 {
    let v = 20.0 * (p_rms / P_REF).log10();
    if v.is_finite() { v.max(SPL_FLOOR_DB) } else { SPL_FLOOR_DB }
}

/// Tonal noise, harmonics m = 1..=`harmonics` of the shaft frequency, on `DEFAULT_SAMPLES`
/// observer times per revolution. See the module doc for the formulation.
pub fn tonal(rotor: &Rotor, perf: &Performance, thickness: &ThicknessModel, air: &Air, obs: &Observer, harmonics: usize) -> Vec<Tone> {
    tonal_samples(rotor, perf, thickness, air, obs, harmonics, DEFAULT_SAMPLES)
}

/// As `tonal` with the number of observer-time samples per revolution given (raised to
/// 2 harmonics + 2 if smaller). Cost O(samples x stations x (1 + panels)) for any blade count.
pub fn tonal_samples(rotor: &Rotor, perf: &Performance, thickness: &ThicknessModel, air: &Air, obs: &Observer, harmonics: usize, samples: usize) -> Vec<Tone> {
    let omega = omega_of(perf);
    let n = samples.max(2 * harmonics + 2);
    let src = sources(rotor, perf, thickness, air, omega);
    let (mut pl, mut pt) = (vec![0.0; n], vec![0.0; n]);
    if omega > 0.0 {
        accumulate(&src, 0.0, omega, air.c, obs.position(), &mut pl, &mut pt);
    }
    let (cos_t, sin_t): (Vec<f64>, Vec<f64>) = (0..n).map(|k| (2.0 * PI * k as f64 / n as f64).sin_cos()).map(|(s, c)| (c, s)).unzip();
    (1..=harmonics)
        .map(|m| {
            // C_m = (1/N) sum p_n exp(-i 2 pi m n / N), blade 0.
            let (mut lr, mut li, mut tr, mut ti) = (0.0, 0.0, 0.0, 0.0);
            for k in 0..n {
                let j = (m * k) % n;
                lr += pl[k] * cos_t[j];
                li -= pl[k] * sin_t[j];
                tr += pt[k] * cos_t[j];
                ti -= pt[k] * sin_t[j];
            }
            // Blade phase sum S_m = sum_k exp(i m psi_k).
            let (sr, si) = rotor.azimuths.iter().fold((0.0, 0.0), |(a, b), &p| {
                let (s, c) = (m as f64 * p).sin_cos();
                (a + c, b + s)
            });
            let mul = |re: f64, im: f64| ((re * sr - im * si) / n as f64, (re * si + im * sr) / n as f64);
            let (l, t) = (mul(lr, li), mul(tr, ti));
            let rms = |z: (f64, f64)| SQRT_2 * z.0.hypot(z.1);
            Tone {
                f: m as f64 * omega / (2.0 * PI),
                spl: spl_of(rms((l.0 + t.0, l.1 + t.1))),
                loading: spl_of(rms(l)),
                thickness: spl_of(rms(t)),
            }
        })
        .collect()
}

/// Bessel function of the first kind J_n(x), integer order, by Bessel's integral
/// J_n(x) = (1 / 2 pi) int_{-pi}^{pi} cos(n tau - x sin tau) dtau with the trapezoid rule, which
/// converges geometrically for this periodic integrand once the point count exceeds n + |x|.
pub fn bessel_j(n: usize, x: f64) -> f64 {
    let k = 64 + 2 * (n + x.abs().ceil() as usize);
    let mut s = 0.0;
    for i in 0..k {
        let tau = -PI + 2.0 * PI * i as f64 / k as f64;
        s += (n as f64 * tau - x * tau.sin()).cos();
    }
    let v = s / k as f64;
    if v.abs() < 1e-15 { 0.0 } else { v }
}

/// Gutin's compact far-field loading noise of a hovering rotor, SPL (dB re 20 uPa) of harmonic m
/// of the blade-passing frequency, B equally spaced blades (Gutin 1936, NACA TM 1195; Goldstein
/// 1976, Aeroacoustics, section 4.3):
///
/// p_m,rms = m B Omega / (2 sqrt(2) pi c d) |-T cos(theta) + Q c / (Omega Re^2)| J_mB(m B Omega Re sin(theta) / c)
///
/// with the rotor thrust T and torque Q concentrated at the effective radius Re = 0.8 R and
/// theta from the thrust axis. It is the far field, compact chord limit of the FW-H loading
/// term (the Doppler factors cancel exactly in the change from emission to reception time), so
/// it checks `tonal` on a rotor whose loads sit at 0.8 R.
pub fn gutin(rotor: &Rotor, perf: &Performance, air: &Air, obs: &Observer, m: usize) -> f64 {
    let b = rotor.blade_count();
    let omega = omega_of(perf);
    let re = GUTIN_EFFECTIVE_RADIUS * rotor.blade.radius;
    if omega <= 0.0 || b == 0 || m == 0 {
        return SPL_FLOOR_DB;
    }
    let mb = m * b;
    let k = mb as f64 * omega / air.c;
    let force = -perf.thrust * obs.theta.cos() + perf.torque * air.c / (omega * re * re);
    let p = k / (2.0 * SQRT_2 * PI * obs.distance) * force.abs() * bessel_j(mb, k * re * obs.theta.sin()).abs();
    spl_of(p)
}

/// A-weighting in dB (IEC 61672-1:2013, annex E): A(f) = 20 log10(R_A(f)) + 2.00.
pub fn a_weight(f: f64) -> f64 {
    let f2 = f * f;
    let (f1, f2c, f3, f4) = (20.598_997f64, 107.652_65f64, 737.862_23f64, 12_194.217f64);
    let ra = f4 * f4 * f2 * f2 / ((f2 + f1 * f1) * ((f2 + f2c * f2c) * (f2 + f3 * f3)).sqrt() * (f2 + f4 * f4));
    20.0 * ra.log10() + 2.00
}

/// Pure-tone atmospheric absorption in dB/m (ISO 9613-1:1993, eqs. 3 to 5 and annex B), at the
/// air's temperature and relative humidity and sea-level pressure 101.325 kPa.
pub fn absorption_db_per_m(f: f64, air: &Air) -> f64 {
    let t = air.temp_c + 273.15;
    let (t0, t01) = (293.15, 273.16);
    let pa_pr = PA_KPA / 101.325;
    // Molar concentration of water vapour, % (annex B).
    let c = -6.8346 * (t01 / t).powf(1.261) + 4.6151;
    let h = (100.0 * air.rh) * 10f64.powf(c) / pa_pr;
    let tr = t / t0;
    let fro = pa_pr * (24.0 + 4.04e4 * h * (0.02 + h) / (0.391 + h));
    let frn = pa_pr * tr.powf(-0.5) * (9.0 + 280.0 * h * (-4.170 * (tr.powf(-1.0 / 3.0) - 1.0)).exp());
    let f2 = f * f;
    8.686
        * f2
        * (1.84e-11 / pa_pr * tr.sqrt()
            + tr.powf(-2.5) * (0.01275 * (-2239.1 / t).exp() / (fro + f2 / fro) + 0.1068 * (-3352.0 / t).exp() / (frn + f2 / frn)))
}

/// A-weighted total in dBA of unweighted bands or tones `(f Hz, SPL dB)`: energies summed after
/// adding `a_weight(f)` to each. `SPL_FLOOR_DB` when empty.
pub fn total_dba(bands: &[(f64, f64)]) -> f64 {
    let e: f64 = bands.iter().map(|&(f, l)| 10f64.powf((l + a_weight(f)) / 10.0)).sum();
    if e > 0.0 { (10.0 * e.log10()).max(SPL_FLOOR_DB) } else { SPL_FLOOR_DB }
}

// ---------------------------------------------------------------------------------------------
// Broadband noise: Brooks, Pope and Marcolini (1989), and the combined spectrum.
//
// Airfoil self-noise per blade segment by the semi-empirical model of Brooks, Pope and
// Marcolini, "Airfoil Self-Noise and Prediction", NASA RP-1218, 1989 (BPM below). Every
// correlation follows the report's own FORTRAN listing (appendix D, subroutines TBLTE, AMIN,
// AMAX, BMIN, BMAX, A0COMP, LBLVS, BLUNT, G5COMP, TIPNOIS, THICK, DIRECTH, DIRECTL), which
// matches the report's equations; the test `bpm_naca0012_case` reproduces its tables D2 and D3.
// Terms: turbulent boundary layer trailing edge noise (pressure side, suction side, and the
// angle-of-attack or separation term, which takes over as stall noise above alpha*_0 =
// min(gamma_0, 12.5 deg)), tip vortex formation (outermost segment only), trailing edge
// bluntness, and laminar boundary layer vortex shedding (LBL-VS). LBL-VS is computed and
// reported, but it is flagged as uncertain here (it depends on laminar separation bubbles at
// low Reynolds number that the BPM NACA 0012 data cannot predict for other sections) and is
// left out of the dBA unless `NoiseOptions::include_lbl` is set.
//
// Segments. One segment per BEMT station per blade: span dr, chord c, local speed U = w (the
// relative speed, `StationLoad::w`), alpha* = |alpha| in degrees (a negative alpha swaps the
// pressure and suction sides), Reynolds number rho w c / mu computed here (the BEMT `re`
// leaves out the swirl), Mach M = w / c0. alpha* is clamped to 0 to 25 deg, the range of the
// BPM data. Displacement thickness at the trailing edge: from the polar data
// (`dstar_top`, `dstar_bot` times c, top = suction side) when the polar lookup was not
// extrapolated, else BPM's fit for a tripped boundary layer (eqs. 2 and 3 for zero angle,
// eqs. 9 and 12 for the angle correction), the tripped fit being the safer choice on a
// moulded or printed blade with a rough leading edge. LBL-VS needs the pressure-side boundary
// layer thickness delta_p, not delta*; it always comes from the untripped fit (eqs. 5 and 8),
// since the mechanism exists only for a laminar boundary layer.
//
// Bluntness. Trailing edge thickness h = `NoiseOptions::te_thickness`, default 0.3 mm (a
// moulded blade; 0.5 mm for a printed one, `TE_THICKNESS_PRINTED`), solid angle between the
// surfaces at the edge Psi = 14 deg (BPM's NACA 0012 value and the code default).
//
// Tip. Only the outermost segment, with alpha_TIP = the tip station's alpha* and the lift
// slope ratio of BPM eq. 67 taken as 1 (no spanwise loading gradient data at the tip), and the
// rounded-tip vortex size l = 0.008 alpha'_TIP c (eq. 63), small drone blades having rounded
// tips.
//
// Rotating source. BPM levels are for a stationary airfoil in a uniform flow, in retarded
// (emission time) coordinates; appendix B notes that this is the same as a source in
// rectilinear motion seen by a fixed observer, the convective amplification being inside the
// directivity functions Dh (eq. B1) and Dl (eq. B2). Following Schlinker and Amiet (1981,
// NASA CR-3470) and Pagano, Barbarino, Casalino and Federico (2010, J. Aircraft 47), the
// emission is averaged over the blade azimuth: at each of `azimuth_steps` emission positions
// the source to observer vector is taken in the segment frame (x_e along the chord from the
// leading edge toward the trailing edge, so the section moves along -x_e; y_e along the span;
// z_e normal), giving r_e, Theta_e (from x_e) and Phi_e (from y_e, in the y_e z_e plane), and
// the Doppler factor 1 - M_r with M_r = (Omega x y) . r_hat / c0 (the blade's own motion in
// the still air). A source frequency f_src is heard at f_src / (1 - M_r), so the observer band
// centred on f collects the source band centred on f (1 - M_r). Amiet's rotor average
// S(w) = (1 / 2 pi) int (w' / w) S'(w') dpsi becomes, for proportional bands, the plain average
// of the band energies at the shifted centres (the factor w' / w cancels the band width
// change). Segments and blades add incoherently; all blades being identical and the average
// covering a whole revolution, the blade sum is the blade count times one blade. Per segment
// everything that does not depend on the azimuth is computed once (`BpmPre`).
//
// Validity (ruling R10). A segment is flagged outside the BPM data when alpha* is at or above
// the stall switch, or Rc < 4e4, or delta*/c > 0.1 on either side (`bpm_outside_data`). Its noise
// is kept, the separation term being driven by the polar delta* (Zawodny, Boyd and Burley 2016
// fed XFOIL boundary layers into BPM the same way), and `Spectrum::broadband_flagged_share`
// gives the A-weighted fraction of the broadband energy that comes from flagged segments. Ruling
// R11 splits it: `broadband_stall_share` (stall switch or thick boundary layer, which separates
// designs) and `broadband_low_re_share` (Rc < 4e4 only, true of every 5-inch prop at hover).
//
// The combined spectrum. Tones from `tonal_samples` (20 harmonics on 256 samples: 0.05 dB from
// the 1024-sample result on the 51466, at a quarter of the cost) take the ISO 9613-1 absorption
// at their own frequency over the observer distance, then fold into the one-third octave bands
// by energy, with edges at the exact centre times 10^(-1/20) and 10^(1/20); tones outside 89 Hz
// to 22.4 kHz are kept in `tones` but drop out of the bands. The broadband terms take the
// absorption at each band centre and add by energy, and the dBA is `total_dba` of the bands.
// ---------------------------------------------------------------------------------------------

/// Nominal one-third octave centres from 100 Hz to 20 kHz, for labels. The computation uses
/// the exact base-10 centres of `third_octave_centres`.
pub const THIRD_OCTAVE_NOMINAL: [f64; 24] = [
    100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0,
    5000.0, 6300.0, 8000.0, 10000.0, 12500.0, 16000.0, 20000.0,
];
/// Trailing edge thickness of a moulded blade, m.
pub const TE_THICKNESS_MOULDED: f64 = 0.3e-3;
/// Trailing edge thickness of a printed blade, m.
pub const TE_THICKNESS_PRINTED: f64 = 0.5e-3;
/// Solid angle between the blade surfaces at the trailing edge, deg (BPM's NACA 0012 value).
pub const TE_ANGLE_DEG: f64 = 14.0;
/// Highest alpha* the BPM correlations are used at, deg (their data reach 25.2 deg).
const BPM_ALPHA_MAX_DEG: f64 = 25.0;

/// Exact one-third octave centres 1000 x 10^(n / 10), n = -10 to 13 (100 Hz to 19.95 kHz).
pub fn third_octave_centres() -> Vec<f64> {
    (-10..=13).map(|n| 1000.0 * 10f64.powf(n as f64 / 10.0)).collect()
}

/// Boundary layer state for the BPM thickness fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trip {
    /// Natural transition (BPM eqs. 5, 6, 8, 13).
    Untripped,
    /// Heavily tripped (BPM eqs. 2, 3, 9, 12).
    Tripped,
}

/// One airfoil segment for the BPM model, SI units except the angles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BpmSegment {
    pub chord: f64,
    pub span: f64,
    /// Free-stream (relative) speed, m/s.
    pub u: f64,
    /// Angle of attack alpha*, deg, 0 to 25.
    pub alpha_deg: f64,
    /// Which BPM fit gives the boundary layer thicknesses when `dstar` is None.
    pub trip: Trip,
    /// Trailing edge displacement thickness (suction side, pressure side), m, overriding the fit.
    pub dstar: Option<(f64, f64)>,
    /// Trailing edge bluntness (thickness h in m, solid angle Psi in deg); None skips the term.
    pub bluntness: Option<(f64, f64)>,
    /// Tip vortex at this tip angle alpha_TIP (deg), rounded tip; None skips the term.
    pub tip_alpha_deg: Option<f64>,
}

/// Source to observer geometry in the BPM segment frame (retarded coordinates).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BpmGeometry {
    /// Distance r_e, m.
    pub r: f64,
    /// Theta_e from the chordwise x_e axis (pointing downstream of the trailing edge), rad.
    pub theta: f64,
    /// Phi_e from the spanwise y_e axis, rad.
    pub phi: f64,
}

/// One-third octave SPL per term (dB re 20 uPa), one entry per frequency asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct BpmBands {
    pub pressure: Vec<f64>,
    pub suction: Vec<f64>,
    /// Angle of attack term, stall noise above alpha*_0.
    pub separation: Vec<f64>,
    pub lbl: Vec<f64>,
    pub bluntness: Vec<f64>,
    pub tip: Vec<f64>,
}

/// BPM boundary layer fits (subroutine THICK; eqs. 2, 3, 5, 6, 8, 9, 12, 13). Returns
/// (delta_p untripped-or-tripped as asked, delta*_s, delta*_p), m.
fn bpm_thickness(c: f64, u: f64, alpha: f64, trip: Trip, nu: f64) -> (f64, f64, f64) {
    let rc = u * c / nu;
    let lr = rc.log10();
    // Zero angle boundary layer thickness. The listing uses eq. 5 (untripped) for both
    // states; delta is only used by LBL-VS, which is an untripped mechanism.
    let delta0 = 10f64.powf(1.6569 - 0.9045 * lr + 0.0596 * lr * lr) * c;
    let deltap = 10f64.powf(-0.04175 * alpha + 0.00106 * alpha * alpha) * delta0;
    let dstr0 = match trip {
        Trip::Tripped if rc <= 0.3e6 => 0.0601 * rc.powf(-0.114) * c,
        Trip::Tripped => 10f64.powf(3.411 - 1.5397 * lr + 0.1059 * lr * lr) * c,
        Trip::Untripped => 10f64.powf(3.0187 - 1.5397 * lr + 0.1059 * lr * lr) * c,
    };
    let dstrp = 10f64.powf(-0.0432 * alpha + 0.00113 * alpha * alpha) * dstr0;
    let dstrs = match trip {
        Trip::Tripped if alpha <= 5.0 => 10f64.powf(0.0679 * alpha) * dstr0,
        Trip::Tripped if alpha <= 12.5 => 0.381 * 10f64.powf(0.1516 * alpha) * dstr0,
        Trip::Tripped => 14.296 * 10f64.powf(0.0258 * alpha) * dstr0,
        Trip::Untripped if alpha <= 7.5 => 10f64.powf(0.0679 * alpha) * dstr0,
        Trip::Untripped if alpha <= 12.5 => 0.0162 * 10f64.powf(0.3066 * alpha) * dstr0,
        Trip::Untripped => 52.42 * 10f64.powf(0.0258 * alpha) * dstr0,
    };
    (deltap, dstrs, dstrp)
}

/// Trailing edge displacement thicknesses (suction side, pressure side) BPM uses for `seg`, m:
/// `seg.dstar` when given, else the fit for `seg.trip`.
pub fn bpm_dstar(seg: &BpmSegment, nu: f64) -> (f64, f64) {
    match seg.dstar {
        Some(d) => d,
        None => {
            let (_, s, p) = bpm_thickness(seg.chord, seg.u, seg.alpha_deg, seg.trip, nu);
            (s, p)
        }
    }
}

/// High-frequency directivity Dh (BPM eq. B1), convection Mach 0.8 M.
fn directivity_h(m: f64, cos_t: f64, sin2_phi: f64) -> f64 {
    let mc = 0.8 * m;
    let a = 1.0 + (m - mc) * cos_t;
    2.0 * (0.5 * (1.0 - cos_t)) * sin2_phi / ((1.0 + m * cos_t) * a * a)
}

/// Low-frequency (translating dipole) directivity Dl (BPM eq. B2).
fn directivity_l(m: f64, cos_t: f64, sin2_phi: f64) -> f64 {
    let d = 1.0 + m * cos_t;
    (1.0 - cos_t * cos_t) * sin2_phi / (d * d * d * d)
}

/// A curve for the lowest Reynolds number (eq. 35).
fn a_min(a: f64) -> f64 {
    let x = a.abs();
    if x <= 0.204 {
        (67.552 - 886.788 * x * x).sqrt() - 8.219
    } else if x <= 0.244 {
        -32.665 * x + 3.981
    } else {
        -142.795 * x * x * x + 103.656 * x * x - 57.757 * x + 6.006
    }
}

/// A curve for the highest Reynolds number (eq. 36).
fn a_max(a: f64) -> f64 {
    let x = a.abs();
    if x <= 0.13 {
        (67.552 - 886.788 * x * x).sqrt() - 8.219
    } else if x <= 0.321 {
        -15.901 * x + 1.098
    } else {
        -4.669 * x * x * x + 3.491 * x * x - 16.699 * x + 1.149
    }
}

/// B curve for the lowest Reynolds number (eq. 41).
fn b_min(b: f64) -> f64 {
    let x = b.abs();
    if x <= 0.13 {
        (16.888 - 886.788 * x * x).sqrt() - 4.109
    } else if x <= 0.145 {
        -83.607 * x + 8.138
    } else {
        -817.81 * x * x * x + 355.21 * x * x - 135.024 * x + 10.619
    }
}

/// B curve for the highest Reynolds number (eq. 42).
fn b_max(b: f64) -> f64 {
    let x = b.abs();
    if x <= 0.1 {
        (16.888 - 886.788 * x * x).sqrt() - 4.109
    } else if x <= 0.187 {
        -31.313 * x + 1.854
    } else {
        -80.541 * x * x * x + 44.174 * x * x - 39.381 * x + 2.344
    }
}

/// a_0(Rc), where the A curve reaches -20 dB (eq. 38).
fn a0_of(rc: f64) -> f64 {
    if rc < 9.52e4 {
        0.57
    } else if rc < 8.57e5 {
        -9.57e-13 * (rc - 8.57e5).powi(2) + 1.13
    } else {
        1.13
    }
}

/// b_0(Rc), where the B curve reaches -20 dB (eq. 44).
fn b0_of(rc: f64) -> f64 {
    if rc < 9.52e4 {
        0.30
    } else if rc < 8.57e5 {
        -4.48e-13 * (rc - 8.57e5).powi(2) + 0.56
    } else {
        0.56
    }
}

/// G5 bluntness spectrum shape at h / delta*_avg and eta (eqs. 76 to 82, subroutine G5COMP).
fn g5_of(hd: f64, eta: f64) -> f64 {
    let mu = if hd < 0.25 {
        0.1211
    } else if hd <= 0.62 {
        -0.2175 * hd + 0.1755
    } else if hd < 1.15 {
        -0.0308 * hd + 0.0596
    } else {
        0.0242
    };
    let m = if hd <= 0.02 {
        0.0
    } else if hd < 0.5 {
        68.724 * hd - 1.35
    } else if hd <= 0.62 {
        308.475 * hd - 121.23
    } else if hd <= 1.15 {
        224.811 * hd - 69.354
    } else if hd < 1.2 {
        1583.28 * hd - 1631.592
    } else {
        268.344
    }
    .max(0.0);
    let eta0 = -((m * m * mu.powi(4)) / (6.25 + m * m * mu * mu)).sqrt();
    let k = 2.5 * (1.0 - (eta0 / mu).powi(2)).max(0.0).sqrt() - 2.5 - m * eta0;
    if eta <= eta0 {
        m * eta + k
    } else if eta <= 0.0 {
        2.5 * (1.0 - (eta / mu).powi(2)).max(0.0).sqrt() - 2.5
    } else if eta <= 0.03616 {
        (1.5625 - 1194.99 * eta * eta).max(0.0).sqrt() - 1.25
    } else {
        -155.543 * eta + 4.375
    }
}

fn db10(x: f64) -> f64 {
    if x > 0.0 { 10.0 * x.log10() } else { SPL_FLOOR_DB }
}

/// Everything BPM needs for one segment that does not depend on the observer geometry or
/// the frequency.
#[derive(Clone, Copy, Debug)]
struct BpmPre {
    u: f64,
    m: f64,
    dss: f64,
    dsp: f64,
    /// 10 log10(delta* M^5 L), pressure and suction sides.
    sc_p: f64,
    sc_s: f64,
    st1: f64,
    st2: f64,
    st1bar: f64,
    ara0: f64,
    ara02: f64,
    brb0: f64,
    k1: f64,
    dk1: f64,
    k2: f64,
    stall: bool,
    /// LBL-VS: delta_p, peak St', G2 + G3 + 10 log10(delta_p M^5 L).
    lbl: (f64, f64, f64),
    /// Bluntness: h, peak St''', G4 + 10 log10(M^5.5 h L), h / delta*_avg, its Psi = 0 image, Psi.
    blunt: Option<(f64, f64, f64, f64, f64, f64)>,
    /// Tip: l, U_max, 10 log10(M^2 M_max^3 l^2).
    tip: Option<(f64, f64, f64)>,
}

impl BpmPre {
    fn new(seg: &BpmSegment, nu: f64, c0: f64) -> BpmPre {
        let (c, u, l) = (seg.chord, seg.u, seg.span);
        let alpha = seg.alpha_deg;
        let rc = u * c / nu;
        let m = u / c0;
        let (deltap_lam, _, _) = bpm_thickness(c, u, alpha, Trip::Untripped, nu);
        let (dss, dsp) = bpm_dstar(seg, nu);
        let m5 = m.powi(5);
        // TBL-TE (subroutine TBLTE, eqs. 24 to 49).
        let st1 = 0.02 * m.powf(-0.6);
        let st2 = if alpha <= 1.333 {
            st1
        } else if alpha <= 12.5 {
            st1 * 10f64.powf(0.0054 * (alpha - 1.333).powi(2))
        } else {
            4.72 * st1
        };
        let ar = |a0: f64| (20.0 + a_min(a0)) / (a_min(a0) - a_max(a0));
        let b0 = b0_of(rc);
        let brb0 = (20.0 + b_min(b0)) / (b_min(b0) - b_max(b0));
        let k1 = if rc < 2.47e5 {
            -4.31 * rc.log10() + 156.3
        } else if rc < 8.0e5 {
            -9.0 * rc.log10() + 181.6
        } else {
            128.5
        };
        let rdp = dsp * u / nu;
        let dk1 = if rdp <= 5000.0 { -alpha * (5.29 - 1.43 * rdp.log10()) } else { 0.0 };
        let gamma = 27.094 * m + 3.31;
        let beta = 72.650 * m + 10.74;
        let gamma0 = 23.430 * m + 4.651;
        let beta0 = -34.190 * m - 13.820;
        let k2 = k1
            + if alpha <= gamma0 - gamma {
                -1000.0
            } else if alpha <= gamma0 + gamma {
                (beta * beta - (beta / gamma).powi(2) * (alpha - gamma0).powi(2)).max(0.0).sqrt() + beta0
            } else {
                -12.0
            };
        // LBL-VS (subroutine LBLVS, eqs. 53 to 60).
        let st1p = if rc <= 1.3e5 {
            0.18
        } else if rc <= 4.0e5 {
            0.001756 * rc.powf(0.3931)
        } else {
            0.28
        };
        let stpk = 10f64.powf(-0.04 * alpha) * st1p;
        let rc0 = if alpha <= 3.0 { 10f64.powf(0.215 * alpha + 4.978) } else { 10f64.powf(0.120 * alpha + 5.263) };
        let d = rc / rc0;
        let ld = d.log10();
        let g2 = if d <= 0.3237 {
            77.852 * ld + 15.328
        } else if d <= 0.5689 {
            65.188 * ld + 9.125
        } else if d <= 1.7579 {
            -114.052 * ld * ld
        } else if d <= 3.0889 {
            -65.188 * ld + 9.125
        } else {
            -77.852 * ld + 15.328
        };
        let g3 = 171.04 - 3.03 * alpha;
        // Bluntness (subroutine BLUNT, eqs. 70 to 82).
        let blunt = seg.bluntness.filter(|&(h, _)| h > 0.0).map(|(h, psi)| {
            let hd = h / (0.5 * (dss + dsp));
            let dh = 1.0 / hd;
            let aterm = 0.212 - 0.0045 * psi;
            let stpeak = if hd >= 0.2 { aterm / (1.0 + 0.235 * dh - 0.0132 * dh * dh) } else { 0.1 * hd + 0.095 - 0.00243 * psi };
            let g4 = if hd <= 5.0 { 17.5 * hd.log10() + 157.5 - 1.114 * psi } else { 169.7 - 1.114 * psi };
            let hdp = 6.724 * hd * hd - 4.019 * hd + 1.107;
            (h, stpeak, g4 + db10(m.powf(5.5) * h * l), hd, hdp, psi)
        });
        // Tip vortex formation (subroutine TIPNOIS, eqs. 61 to 67), rounded tip.
        let tip = seg.tip_alpha_deg.map(|at| at.abs()).filter(|&at| at > 0.0).map(|at| {
            let lt = 0.008 * at * c;
            let mm = (1.0 + 0.036 * at) * m;
            (lt, mm * c0, db10(m * m * mm.powi(3) * lt * lt))
        });
        BpmPre {
            u,
            m,
            dss,
            dsp,
            sc_p: db10(dsp * m5 * l),
            sc_s: db10(dss * m5 * l),
            st1,
            st2,
            st1bar: 0.5 * (st1 + st2),
            ara0: ar(a0_of(rc)),
            ara02: ar(a0_of(3.0 * rc)),
            brb0,
            k1,
            dk1,
            k2,
            stall: alpha >= gamma0 || alpha > 12.5,
            lbl: (deltap_lam, stpk, g2 + g3 + db10(deltap_lam * m5 * l)),
            blunt,
            tip,
        }
    }

    /// Band levels [pressure, suction, separation, LBL-VS, bluntness, tip] at frequency f for
    /// the geometry term g = 10 log10(1 / r^2) and the directivities Dh, Dl. Every level is
    /// floored at `SPL_FLOOR_DB` (the listing floors the TBL-TE terms at -100 dB).
    fn levels(&self, f: f64, g: f64, dh: f64, dl: f64) -> [f64; 6] {
        let fl = |x: f64| if x.is_finite() { x.max(SPL_FLOOR_DB) } else { SPL_FLOOR_DB };
        // A zero directivity (straight downstream along the chord) is silent, not -100 dB.
        let ldb = |d: f64| if d > 0.0 { 10.0 * d.log10() } else { -1000.0 };
        let ldh = ldb(dh);
        let a_shape = |a: f64, ar: f64| {
            let lo = a_min(a);
            lo + ar * (a_max(a) - lo)
        };
        let sts = f * self.dss / self.u;
        let (p, s, sep) = if !self.stall {
            let stp = f * self.dsp / self.u;
            let p = a_shape((stp / self.st1).log10(), self.ara0) + self.k1 - 3.0 + self.sc_p + ldh + g + self.dk1;
            let s = a_shape((sts / self.st1bar).log10(), self.ara0) + self.k1 - 3.0 + self.sc_s + ldh + g;
            let b = (sts / self.st2).log10().abs();
            let bl = b_min(b);
            let sep = bl + self.brb0 * (b_max(b) - bl) + self.k2 + self.sc_s + ldh + g;
            (p, s, sep)
        } else {
            // Stall (eq. 30 and eq. 47): the A curve at 3 Rc replaces the B curve, the low
            // frequency directivity Dl applies, and the side terms vanish.
            let b = (sts / self.st2).log10().abs();
            let sep = a_shape(b, self.ara02) + self.k2 + self.sc_s + ldb(dl) + g;
            (SPL_FLOOR_DB, SPL_FLOOR_DB, sep)
        };
        let (dp, stpk, lbase) = self.lbl;
        let e = (f * dp / self.u) / stpk;
        let le = e.log10();
        let g1 = if e < 0.5974 {
            39.8 * le - 11.12
        } else if e <= 0.8545 {
            98.409 * le + 2.0
        } else if e < 1.17 {
            -5.076 + (2.484 - 506.25 * le * le).max(0.0).sqrt()
        } else if e < 1.674 {
            -98.409 * le + 2.0
        } else {
            -39.8 * le - 11.12
        };
        let lbl = g1 + lbase + ldh + g;
        let blunt = match self.blunt {
            Some((h, stpeak, base, hd, hdp, psi)) => {
                let eta = (f * h / self.u / stpeak).log10();
                let g514 = g5_of(hd, eta);
                let g50 = g5_of(hdp, eta);
                let g5 = (g50 + 0.0714 * psi * (g514 - g50)).min(0.0).min(g5_of(0.25, eta));
                base + g5 + ldh + g
            }
            None => SPL_FLOOR_DB,
        };
        let tip = match self.tip {
            Some((lt, um, base)) => {
                let st = f * lt / um;
                126.0 - 30.5 * (st.log10() + 0.3).powi(2) + base + ldh + g
            }
            None => SPL_FLOOR_DB,
        };
        [fl(p), fl(s), fl(sep), fl(lbl), fl(blunt), fl(tip)]
    }
}

/// BPM self-noise of one stationary segment at one observer, one-third octave SPL per term at
/// each centre frequency in `freqs` (Hz). nu is the kinematic viscosity (m^2/s), c0 the speed
/// of sound (m/s). This is the report's program PREDICT for a single segment.
pub fn bpm_segment(seg: &BpmSegment, geo: &BpmGeometry, nu: f64, c0: f64, freqs: &[f64]) -> BpmBands {
    let pre = BpmPre::new(seg, nu, c0);
    let cos_t = geo.theta.cos();
    let sin2_phi = geo.phi.sin().powi(2);
    let dh = directivity_h(pre.m, cos_t, sin2_phi);
    let dl = directivity_l(pre.m, cos_t, sin2_phi);
    let g = db10(1.0 / (geo.r * geo.r));
    let mut out = BpmBands { pressure: vec![], suction: vec![], separation: vec![], lbl: vec![], bluntness: vec![], tip: vec![] };
    for &f in freqs {
        let l = pre.levels(f, g, dh, dl);
        out.pressure.push(l[0]);
        out.suction.push(l[1]);
        out.separation.push(l[2]);
        out.lbl.push(l[3]);
        out.bluntness.push(l[4]);
        out.tip.push(l[5]);
    }
    out
}

/// Options of the broadband model and the combined spectrum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseOptions {
    /// Trailing edge thickness h, m (0.3 mm moulded, 0.5 mm printed).
    pub te_thickness: f64,
    /// Trailing edge solid angle Psi, deg.
    pub te_angle_deg: f64,
    /// Add LBL-VS into the total and the dBA (off by default: uncertain at these Re).
    pub include_lbl: bool,
    /// Emission azimuth positions per revolution for the rotating-source average.
    pub azimuth_steps: usize,
    /// Shaft harmonics of the tonal part.
    pub harmonics: usize,
    /// Observer-time samples per revolution of the tonal part.
    pub tonal_samples: usize,
}

impl Default for NoiseOptions {
    fn default() -> Self {
        NoiseOptions { te_thickness: TE_THICKNESS_MOULDED, te_angle_deg: TE_ANGLE_DEG, include_lbl: false, azimuth_steps: 30, harmonics: 20, tonal_samples: 256 }
    }
}

/// Per-term one-third octave levels `(exact centre Hz, SPL dB)`, for plots.
#[derive(Clone, Debug, PartialEq)]
pub struct SpectrumParts {
    /// Tones folded into the bands (empty bands at `SPL_FLOOR_DB`).
    pub tonal: Vec<(f64, f64)>,
    /// TBL-TE pressure plus suction side.
    pub tbl_te: Vec<(f64, f64)>,
    /// TBL-TE angle of attack term (separation, stall).
    pub separation: Vec<(f64, f64)>,
    pub tip: Vec<(f64, f64)>,
    pub bluntness: Vec<(f64, f64)>,
    /// LBL-VS, always computed, in the total only with `NoiseOptions::include_lbl`.
    pub lbl_vs: Vec<(f64, f64)>,
}

impl SpectrumParts {
    fn map(&self, f: impl Fn(f64) -> f64) -> SpectrumParts {
        let m = |v: &[(f64, f64)]| v.iter().map(|&(a, b)| (a, f(b))).collect::<Vec<_>>();
        SpectrumParts { tonal: m(&self.tonal), tbl_te: m(&self.tbl_te), separation: m(&self.separation), tip: m(&self.tip), bluntness: m(&self.bluntness), lbl_vs: m(&self.lbl_vs) }
    }

    /// Energy sum of the broadband terms (with LBL-VS when `lbl`), per band.
    fn broadband(&self, lbl: bool) -> Vec<(f64, f64)> {
        (0..self.tbl_te.len())
            .map(|i| {
                let mut e = pow10(self.tbl_te[i].1) + pow10(self.separation[i].1) + pow10(self.tip[i].1) + pow10(self.bluntness[i].1);
                if lbl {
                    e += pow10(self.lbl_vs[i].1);
                }
                (self.tbl_te[i].0, db10(e))
            })
            .collect()
    }
}

fn pow10(l: f64) -> f64 {
    10f64.powf(l / 10.0)
}

/// Rotor noise spectrum at one observer.
#[derive(Clone, Debug, PartialEq)]
pub struct Spectrum {
    /// Shaft harmonics, after absorption at each tone's frequency over the distance.
    pub tones: Vec<Tone>,
    /// Total per one-third octave band `(exact centre Hz, SPL dB)`, unweighted, after absorption.
    pub bands: Vec<(f64, f64)>,
    /// A-weighted total of `bands`.
    pub dba: f64,
    /// A-weighted total of the tonal part alone.
    pub tonal_dba: f64,
    /// A-weighted total of the broadband part in the total (LBL-VS only when included).
    pub broadband_dba: f64,
    /// Per-term breakdown, same bands, after absorption.
    pub parts: SpectrumParts,
    /// Fraction (0 to 1) of the broadband energy in the total, A-weighted and after absorption,
    /// that comes from segments outside the BPM data (`bpm_outside_data`). 0 when there is no
    /// broadband energy.
    pub broadband_flagged_share: f64,
    /// As `broadband_flagged_share`, for segments flagged by the stall criterion only (alpha* at
    /// or above the stall switch, or delta*/c above `BPM_DSTAR_MAX` on either side).
    pub broadband_stall_share: f64,
    /// As `broadband_flagged_share`, for segments flagged by the Reynolds criterion only
    /// (Rc below `BPM_RE_MIN`).
    pub broadband_low_re_share: f64,
}

/// Which BPM validity criteria a segment fails (rulings R10 and R11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BpmValidity {
    /// alpha* at or above the stall switch, or delta*/c above `BPM_DSTAR_MAX` on either side.
    pub stall: bool,
    /// Rc below `BPM_RE_MIN`.
    pub low_re: bool,
}

impl BpmValidity {
    /// True when any criterion fails (the segment is outside the BPM data).
    pub fn outside(&self) -> bool {
        self.stall || self.low_re
    }
}

/// Reynolds number below which a segment is outside the BPM data. The BPM tests ran NACA 0012
/// sections of 2.54 to 30.48 cm chord at up to 71.3 m/s; 4e4 is taken as the low edge of that
/// data (ruling R10).
pub const BPM_RE_MIN: f64 = 4.0e4;
/// Trailing edge displacement thickness over chord above which a segment is outside the BPM
/// data, either side (the tripped NACA 0012 fits stay below about 0.1 c up to the stall angles
/// tested; ruling R10).
pub const BPM_DSTAR_MAX: f64 = 0.1;

/// Which BPM validity criteria `seg` fails, i.e. where the correlations are used outside their
/// NACA 0012 data (rulings R10, R11):
/// alpha* at or above the stall switch angle (min(gamma_0, 12.5 deg), where the separation term
/// becomes stall noise), or Rc below `BPM_RE_MIN`, or delta*/c above `BPM_DSTAR_MAX` on either
/// side. The noise is still computed (the separation term driven by the polar delta*, as in
/// Zawodny, Boyd and Burley 2016, AHS 72nd Forum, who fed XFOIL boundary layers into BPM); the
/// flag only says how far to trust it.
pub fn bpm_outside_data(seg: &BpmSegment, nu: f64, c0: f64) -> BpmValidity {
    let pre = BpmPre::new(seg, nu, c0);
    let rc = seg.u * seg.chord / nu;
    BpmValidity { stall: pre.stall || pre.dss / seg.chord > BPM_DSTAR_MAX || pre.dsp / seg.chord > BPM_DSTAR_MAX, low_re: rc < BPM_RE_MIN }
}

/// The BPM segments of one blade with the station each comes from (section comment above for
/// the choices). Stations with no speed, chord or width are skipped.
fn rotor_segments(rotor: &Rotor, perf: &Performance, o: &NoiseOptions) -> Vec<(usize, Station, BpmSegment)> {
    let st = rotor.stations(perf.loads.len());
    let last = st.len().saturating_sub(1);
    let mut out = Vec::with_capacity(st.len());
    for (i, (s, l)) in st.iter().zip(&perf.loads).enumerate() {
        if !(l.w > 0.0 && s.chord > 0.0 && s.dr > 0.0) {
            continue;
        }
        let signed = l.alpha.to_degrees();
        let alpha = signed.abs().min(BPM_ALPHA_MAX_DEG);
        let dstar = if !l.extrapolated && l.dstar_top > 0.0 && l.dstar_bot > 0.0 {
            // top = suction side for positive alpha; a negative alpha swaps them.
            let (top, bot) = (l.dstar_top * s.chord, l.dstar_bot * s.chord);
            Some(if signed >= 0.0 { (top, bot) } else { (bot, top) })
        } else {
            None
        };
        let seg = BpmSegment {
            chord: s.chord,
            span: s.dr,
            u: l.w,
            alpha_deg: alpha,
            trip: Trip::Tripped,
            dstar,
            bluntness: Some((o.te_thickness, o.te_angle_deg)),
            tip_alpha_deg: if i == last { Some(alpha) } else { None },
        };
        out.push((i, *s, seg));
    }
    out
}

/// Per station of `perf.loads`, whether its BPM segment is outside the BPM data
/// (`bpm_outside_data`); nothing flagged for a skipped station.
pub fn broadband_flags(rotor: &Rotor, perf: &Performance, air: &Air) -> Vec<BpmValidity> {
    let nu = air.mu / air.rho;
    let mut out = vec![BpmValidity::default(); perf.loads.len()];
    for (i, _, seg) in rotor_segments(rotor, perf, &NoiseOptions::default()) {
        out[i] = bpm_outside_data(&seg, nu, air.c);
    }
    out
}

/// Source to observer view of a trailing edge point `te` (blade frame) with chord axis `xe` and
/// normal `ze`, the observer at `xb` in the blade frame: (r_e, cos Theta_e, sin^2 Phi_e, Doppler
/// factor 1 - M_r). M_r > 0 (factor below 1) when the section moves toward the observer, so a
/// source frequency f_src is heard higher, at f_src / (1 - M_r).
fn emission_view(te: [f64; 3], xe: [f64; 3], ze: [f64; 3], omega: f64, xb: [f64; 3], c0: f64) -> Option<(f64, f64, f64, f64)> {
    let d = [xb[0] - te[0], xb[1] - te[1], xb[2] - te[2]];
    let r = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if r <= 0.0 {
        return None;
    }
    let u = [d[0] / r, d[1] / r, d[2] / r];
    let cos_t = u[0] * xe[0] + u[1] * xe[1] + u[2] * xe[2];
    // y_e is the span e_r = x of the blade frame.
    let (uy, uz) = (u[0], u[0] * ze[0] + u[1] * ze[1] + u[2] * ze[2]);
    let q = uy * uy + uz * uz;
    let sin2_phi = if q > 1e-24 { uz * uz / q } else { 1.0 };
    // Section velocity Omega e_z x te.
    let mr = (-omega * te[1] * u[0] + omega * te[0] * u[1]) / c0;
    Some((r, cos_t, sin2_phi, 1.0 - mr))
}

/// Band energies (Pa^2 over p_ref^2) of the broadband terms, without LBL-VS (index 0) and with
/// it (index 1): from all segments, from flagged segments (any criterion), from stall-flagged
/// and from low-Re-flagged segments.
struct FlaggedEnergy {
    all: [Vec<f64>; 2],
    any: [Vec<f64>; 2],
    stall: [Vec<f64>; 2],
    low_re: [Vec<f64>; 2],
}

fn broadband_core(rotor: &Rotor, perf: &Performance, air: &Air, obs: &Observer, o: &NoiseOptions) -> (SpectrumParts, FlaggedEnergy) {
    let fc = third_octave_centres();
    let nb = fc.len();
    let mut e = vec![[0.0f64; 6]; nb];
    let z = || [vec![0.0; nb], vec![0.0; nb]];
    let mut fe = FlaggedEnergy { all: z(), any: z(), stall: z(), low_re: z() };
    let omega = omega_of(perf);
    let nu = air.mu / air.rho;
    let n_az = o.azimuth_steps.max(1);
    let x = obs.position();
    let blades = rotor.blade_count() as f64;
    // Observer position seen from the rotating blade frame at each emission azimuth.
    let obs_b: Vec<[f64; 3]> = (0..n_az)
        .map(|j| {
            let (s, c) = (2.0 * PI * j as f64 / n_az as f64).sin_cos();
            [c * x[0] + s * x[1], -s * x[0] + c * x[1], x[2]]
        })
        .collect();
    for (_, s, seg) in rotor_segments(rotor, perf, o) {
        let pre = BpmPre::new(&seg, nu, air.c);
        let flagged = bpm_outside_data(&seg, nu, air.c);
        // Segment frame in the blade frame at azimuth 0 (e_r = x, e_t = y, e_z = z): x_e along
        // the chord from LE to TE, y_e spanwise, z_e = x_e x y_e. Source at the trailing edge.
        let (cb, sb) = (s.twist.cos(), s.twist.sin());
        let xe = [0.0, -cb, -sb];
        let ze = [0.0, -sb, cb];
        let te = [s.r + 0.75 * s.chord * xe[0], -s.x_qc + 0.75 * s.chord * xe[1], s.z + 0.75 * s.chord * xe[2]];
        let w = blades / n_az as f64;
        for &xb in &obs_b {
            let Some((r, cos_t, sin2_phi, dop)) = emission_view(te, xe, ze, omega, xb, air.c) else { continue };
            let dh = directivity_h(pre.m, cos_t, sin2_phi);
            let dl = directivity_l(pre.m, cos_t, sin2_phi);
            let g = db10(1.0 / (r * r));
            for (k, &f) in fc.iter().enumerate() {
                let lv = pre.levels(f * dop, g, dh, dl);
                let mut sum = 0.0;
                for t in 0..6 {
                    let v = w * pow10(lv[t]);
                    e[k][t] += v;
                    if t != 3 {
                        sum += v;
                    }
                }
                let lbl = w * pow10(lv[3]);
                for (j, v) in [sum, sum + lbl].into_iter().enumerate() {
                    fe.all[j][k] += v;
                    if flagged.outside() {
                        fe.any[j][k] += v;
                    }
                    if flagged.stall {
                        fe.stall[j][k] += v;
                    }
                    if flagged.low_re {
                        fe.low_re[j][k] += v;
                    }
                }
            }
        }
    }
    let col = |t: usize| fc.iter().zip(&e).map(|(&f, v)| (f, db10(v[t]))).collect::<Vec<_>>();
    let tbl = fc.iter().zip(&e).map(|(&f, v)| (f, db10(v[0] + v[1]))).collect();
    let parts = SpectrumParts { tonal: fc.iter().map(|&f| (f, SPL_FLOOR_DB)).collect(), tbl_te: tbl, separation: col(2), tip: col(5), bluntness: col(4), lbl_vs: col(3) };
    (parts, fe)
}

/// BPM broadband noise of the whole rotor at `obs`, per term, no absorption (see the section
/// comment above for the segment choices and the rotating-source average).
pub fn broadband_parts(rotor: &Rotor, perf: &Performance, air: &Air, obs: &Observer, o: &NoiseOptions) -> SpectrumParts {
    broadband_core(rotor, perf, air, obs, o).0
}

/// BPM broadband noise of the rotor at `obs` with the default options: total per one-third
/// octave band `(exact centre Hz, SPL dB)` from 100 Hz to 20 kHz, unweighted, no absorption,
/// LBL-VS left out (see `broadband_parts`).
pub fn broadband(rotor: &Rotor, perf: &Performance, air: &Air, obs: &Observer) -> Vec<(f64, f64)> {
    let o = NoiseOptions::default();
    broadband_parts(rotor, perf, air, obs, &o).broadband(o.include_lbl)
}

/// Tonal plus broadband spectrum at `obs` with the default `NoiseOptions`.
pub fn spectrum(rotor: &Rotor, perf: &Performance, thick: &ThicknessModel, air: &Air, obs: &Observer) -> Spectrum {
    spectrum_with(rotor, perf, thick, air, obs, &NoiseOptions::default())
}

/// Tonal plus broadband spectrum at `obs`: tones folded into the one-third octave bands by
/// energy after absorption at each tone's frequency, broadband added by energy after ISO 9613-1
/// absorption over `obs.distance` at each band centre, dBA by `total_dba`.
pub fn spectrum_with(rotor: &Rotor, perf: &Performance, thick: &ThicknessModel, air: &Air, obs: &Observer, o: &NoiseOptions) -> Spectrum {
    let raw = tonal_samples(rotor, perf, thick, air, obs, o.harmonics, o.tonal_samples);
    let (mut parts, fe) = broadband_core(rotor, perf, air, obs, o);
    // Absorption at each band centre and at each tone's own frequency, floored like every level.
    let absorb = |f: f64, l: f64| if l <= SPL_FLOOR_DB { SPL_FLOOR_DB } else { (l - absorption_db_per_m(f, air) * obs.distance).max(SPL_FLOOR_DB) };
    for v in [&mut parts.tbl_te, &mut parts.separation, &mut parts.tip, &mut parts.bluntness, &mut parts.lbl_vs] {
        v.iter_mut().for_each(|b| b.1 = absorb(b.0, b.1));
    }
    let tones: Vec<Tone> = raw.iter().map(|t| Tone { f: t.f, spl: absorb(t.f, t.spl), loading: absorb(t.f, t.loading), thickness: absorb(t.f, t.thickness) }).collect();
    let (lo, hi) = (10f64.powf(-0.05), 10f64.powf(0.05));
    let mut te = vec![0.0; parts.tonal.len()];
    for t in &tones {
        if let Some(k) = parts.tonal.iter().position(|&(fc, _)| t.f >= fc * lo && t.f < fc * hi) {
            te[k] += pow10(t.spl);
        }
    }
    for (b, e) in parts.tonal.iter_mut().zip(&te) {
        b.1 = db10(*e);
    }
    // Share of the A-weighted broadband energy (after absorption) from flagged segments.
    let j = o.include_lbl as usize;
    let weights: Vec<f64> = parts.tbl_te.iter().map(|&(fc, _)| pow10(a_weight(fc) - absorption_db_per_m(fc, air) * obs.distance)).collect();
    let weighted = |v: &[f64]| v.iter().zip(&weights).map(|(e, w)| e * w).sum::<f64>();
    let ea = weighted(&fe.all[j]);
    let share = |v: &[f64]| if ea > 0.0 { (weighted(v) / ea).clamp(0.0, 1.0) } else { 0.0 };
    let (any, stall, low_re) = (share(&fe.any[j]), share(&fe.stall[j]), share(&fe.low_re[j]));
    let bb = parts.broadband(o.include_lbl);
    let bands: Vec<(f64, f64)> = bb.iter().zip(&parts.tonal).map(|(b, t)| (b.0, db10(pow10(b.1) + pow10(t.1)))).collect();
    Spectrum { tones, dba: total_dba(&bands), tonal_dba: total_dba(&parts.tonal), broadband_dba: total_dba(&bb), bands, parts, broadband_flagged_share: any, broadband_stall_share: stall, broadband_low_re_share: low_re }
}

/// The full quad: four incoherent rotors at the same distance, +10 log10(4) dB on every band,
/// term and tone, the dBA recomputed (spec 4.4, stated as a simplification). The flagged share
/// and its split are unchanged.
pub fn quad(s: &Spectrum) -> Spectrum {
    let k = 10.0 * 4f64.log10();
    let add = |l: f64| l + k;
    let tones = s.tones.iter().map(|t| Tone { f: t.f, spl: add(t.spl), loading: add(t.loading), thickness: add(t.thickness) }).collect();
    let parts = s.parts.map(add);
    let bands: Vec<(f64, f64)> = s.bands.iter().map(|&(f, l)| (f, add(l))).collect();
    Spectrum { tones, dba: total_dba(&bands), tonal_dba: s.tonal_dba + k, broadband_dba: s.broadband_dba + k, bands, parts, broadband_flagged_share: s.broadband_flagged_share, broadband_stall_share: s.broadband_stall_share, broadband_low_re_share: s.broadband_low_re_share }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::bemt::{rpm_for_thrust, BemtOptions, StationLoad};
    use crate::prop::blade::{even_azimuths, gemfan_51466, gemfan_51466_identified, modulated_azimuths, Bezier4, Blade};
    use crate::prop::motor::Motor;
    use crate::prop::polar::PolarSet;
    use crate::prop::HOVER_THRUST_N;
    use std::path::PathBuf;

    fn docs() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5")
    }

    fn polars() -> PolarSet {
        PolarSet::load(&docs().join("polars.json")).expect("polars.json loads")
    }

    /// Blade with constant chord and twist, Clark Y (index 3 in polars.json) everywhere.
    fn plain_blade(radius: f64, hub: f64, chord: f64, twist_deg: f64, tc: f64) -> Blade {
        Blade {
            radius,
            hub_radius: hub,
            chord: Bezier4([chord / radius; 4]),
            twist: Bezier4([twist_deg; 4]),
            airfoil_root: 3,
            airfoil_tip: 3,
            tc_root: tc,
            tc_tip: tc,
            tc_hub: 0.0,
            root_chord_min: 0.0,
            hub_ramp_end: crate::prop::blade::HUB_BLEND_END,
            tip_start: 1.0,
            sweep_deg: 0.0,
            rake: 0.0,
            table: None,
        }
    }

    /// Performance with the given per-blade loads per unit span at each station, totals summed.
    fn perf_from(rotor: &Rotor, rpm: f64, n: usize, load: impl Fn(f64) -> (f64, f64)) -> Performance {
        let st = rotor.stations(n);
        let b = rotor.blade_count() as f64;
        let loads: Vec<StationLoad> = st
            .iter()
            .map(|s| {
                let (dt, dq) = load(s.r);
                StationLoad { r: s.r, dt, dq, w: 0.0, phi: 0.0, alpha: 0.0, re: 0.0, cl: 0.0, cd: 0.0, dstar_top: 0.0, dstar_bot: 0.0, extrapolated: false }
            })
            .collect();
        let thrust = b * st.iter().zip(&loads).map(|(s, l)| l.dt * s.dr).sum::<f64>();
        let torque = b * st.iter().zip(&loads).map(|(s, l)| l.dq * s.dr).sum::<f64>();
        let omega = rpm * PI / 30.0;
        Performance {
            rpm,
            thrust,
            torque,
            power: torque * omega,
            ct: 0.0,
            cp: 0.0,
            fm: 0.0,
            tip_mach: omega * rotor.blade.radius / 340.3,
            loads,
        }
    }

    /// Realistic-looking hover loads on a 66 mm blade: thrust and torque growing with r^2.
    fn hover_like(rotor: &Rotor) -> Performance {
        perf_from(rotor, 24_000.0, 30, |r| (60.0 * (r / 0.066).powi(2), 1.2 * (r / 0.066).powi(2)))
    }

    #[test]
    fn a_weight_reference_values() {
        for (f, a) in [(100.0, -19.1), (1000.0, 0.0), (10_000.0, -2.5)] {
            assert!((a_weight(f) - a).abs() < 0.1, "A({f}) = {} not {a}", a_weight(f));
        }
    }

    #[test]
    fn total_dba_sums_weighted_energy() {
        // Two 60 dB tones at 1 kHz (A = 0): 63.01 dBA. A lone 100 Hz tone: 60 - 19.1.
        assert!((total_dba(&[(1000.0, 60.0), (1000.0, 60.0)]) - 63.0103).abs() < 0.01);
        assert!((total_dba(&[(100.0, 60.0)]) - (60.0 + a_weight(100.0))).abs() < 1e-9);
        assert!(total_dba(&[]).is_finite());
    }

    #[test]
    fn absorption_iso_9613_reference() {
        // ISO 9613-1 at 20 C, 50 % RH, 101.325 kPa: 1 kHz 4.66 dB/km (table 1). Above it the
        // coefficient climbs steeply (about 29 dB/km at 4 kHz from the same equations).
        let air = Air { temp_c: 20.0, rh: 0.5, ..Air::sea_level() };
        let a1 = absorption_db_per_m(1000.0, &air) * 1000.0;
        let a4 = absorption_db_per_m(3981.07, &air) * 1000.0;
        assert!((a1 - 4.66).abs() < 0.05, "1 kHz {a1} dB/km");
        assert!(a4 > 4.0 * a1 && a4 < 40.0, "4 kHz {a4} dB/km");
        let mut last = 0.0;
        for f in [63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0] {
            let a = absorption_db_per_m(f, &Air::sea_level());
            assert!(a > last && a.is_finite());
            last = a;
        }
    }

    #[test]
    fn bessel_values() {
        // Abramowitz and Stegun table 9.1.
        assert!((bessel_j(0, 1.0) - 0.765_197_686_6).abs() < 1e-9);
        assert!((bessel_j(2, 1.0) - 0.114_903_484_9).abs() < 1e-9);
        assert!((bessel_j(6, 5.0) - 0.131_048_731_6).abs() < 1e-9);
        assert_eq!(bessel_j(3, 0.0), 0.0);
    }

    #[test]
    fn thickness_model_reads_airfoil_files() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let tm = ThicknessModel::new(&rotor, &docs().join("airfoils"), 20).unwrap();
        assert_eq!(tm.panels(), 20);
        // Clark Y file t/c 0.117 (polars.json lists 0.11707).
        let tc = tm.file_tc(3).unwrap();
        assert!((tc - 0.117).abs() < 0.002, "clark y t/c {tc}");
        assert!(ThicknessModel::new(&rotor, &docs().join("nowhere"), 20).is_err());
        assert!(ThicknessModel::new(&rotor, &docs().join("airfoils"), 0).is_err());
    }

    #[test]
    fn thickness_model_reused_across_airfoils() {
        // Built from a rotor on airfoils (0, 0), evaluated on a rotor on (3, 5): same thickness
        // noise as a model built from the second rotor.
        let mut b0 = plain_blade(0.066, 0.008, 0.012, 20.0, 0.1);
        b0.airfoil_root = 0;
        b0.airfoil_tip = 0;
        let mut b35 = b0.clone();
        b35.airfoil_root = 3;
        b35.airfoil_tip = 5;
        let first = Rotor { blade: b0, azimuths: even_azimuths(3) };
        let second = Rotor { blade: b35, azimuths: even_azimuths(3) };
        let reused = ThicknessModel::new(&first, &docs().join("airfoils"), 16).unwrap();
        let direct = ThicknessModel::new(&second, &docs().join("airfoils"), 16).unwrap();
        let perf = hover_like(&second);
        let obs = Observer { distance: 1.0, theta: PI / 2.0 };
        let a = tonal(&second, &perf, &reused, &Air::sea_level(), &obs, 6);
        let b = tonal(&second, &perf, &direct, &Air::sea_level(), &obs, 6);
        assert!(a[2].thickness > 30.0);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.thickness, y.thickness);
            assert_eq!(x.spl, y.spl);
        }
    }

    #[test]
    #[should_panic(expected = "not loaded")]
    fn thickness_model_missing_airfoil_panics() {
        let tm = ThicknessModel::with_names(
            &Rotor { blade: plain_blade(0.066, 0.008, 0.012, 20.0, 0.1), azimuths: even_azimuths(3) },
            &docs().join("airfoils"),
            &["e387".to_string(), "sd7037".to_string(), "s1223".to_string(), "clarky".to_string()],
            8,
        )
        .unwrap();
        let mut blade = plain_blade(0.066, 0.008, 0.012, 20.0, 0.1);
        blade.airfoil_tip = 6;
        let rotor = Rotor { blade, azimuths: even_azimuths(3) };
        tonal(&rotor, &hover_like(&rotor), &tm, &Air::sea_level(), &Observer { distance: 1.0, theta: 1.0 }, 3);
    }

    #[test]
    fn loading_matches_gutin() {
        // One compact station at exactly 0.8 R (hub 0.6 R, one element): the FW-H loading term
        // and Gutin see the same source radius. B 2, tip Mach 0.3, theta 60 deg, far field.
        let (radius, b) = (0.1, 2);
        let rotor = Rotor { blade: plain_blade(radius, 0.06, 0.01, 10.0, 0.0), azimuths: even_azimuths(b) };
        let st = rotor.stations(1);
        assert!((st[0].r - 0.08).abs() < 1e-12);
        let air = Air::sea_level();
        let omega = 0.3 * air.c / radius;
        let rpm = omega * 30.0 / PI;
        let (t, q) = (5.0, 0.1);
        let dr = st[0].dr;
        let perf = perf_from(&rotor, rpm, 1, |_| (t / (b as f64 * dr), q / (b as f64 * dr)));
        assert!((perf.thrust - t).abs() < 1e-12 && (perf.torque - q).abs() < 1e-12);
        let obs = Observer { distance: 100.0, theta: 60f64.to_radians() };
        let tones = tonal(&rotor, &perf, &ThicknessModel::none(), &air, &obs, 3 * b);
        for m in 1..=3 {
            let fwh = tones[m * b - 1].loading;
            let g = gutin(&rotor, &perf, &air, &obs, m);
            eprintln!("Gutin check m {m}: FW-H {fwh:.3} dB, Gutin {g:.3} dB, diff {:.4}", fwh - g);
            assert!((fwh - g).abs() < 1.0, "m {m}: FW-H {fwh} Gutin {g}");
        }
    }

    #[test]
    fn even_spacing_only_bpf_multiples() {
        let rotor = Rotor { blade: plain_blade(0.066, 0.008, 0.012, 20.0, 0.1), azimuths: even_azimuths(3) };
        let perf = hover_like(&rotor);
        let tm = ThicknessModel::new(&rotor, &docs().join("airfoils"), 16).unwrap();
        let obs = Observer { distance: 1.0, theta: 135f64.to_radians() };
        let tones = tonal(&rotor, &perf, &tm, &Air::sea_level(), &obs, 12);
        let bpf = tones[2].spl;
        assert!(bpf > 40.0, "BPF {bpf} dB");
        for (i, t) in tones.iter().enumerate() {
            if (i + 1) % 3 != 0 {
                assert!(t.spl < bpf - 60.0, "shaft harmonic {} at {} dB vs BPF {bpf}", i + 1, t.spl);
            }
        }
    }

    #[test]
    fn blade_phase_sum_matches_direct_history() {
        // tonal() computes one blade and adds the others by their azimuth phase; the direct
        // per-blade time history must give the same harmonics.
        let rotor = Rotor { blade: plain_blade(0.066, 0.008, 0.012, 20.0, 0.1), azimuths: modulated_azimuths(5, 0.25) };
        let perf = hover_like(&rotor);
        let tm = ThicknessModel::new(&rotor, &docs().join("airfoils"), 8).unwrap();
        let air = Air::sea_level();
        let obs = Observer { distance: 1.0, theta: 110f64.to_radians() };
        let n = 512;
        let tones = tonal_samples(&rotor, &perf, &tm, &air, &obs, 8, n);
        let (pl, pt) = pressure_history(&rotor, &perf, &tm, &air, &obs, n);
        for (i, tone) in tones.iter().enumerate() {
            let m = (i + 1) as f64;
            let (mut re, mut im) = (0.0, 0.0);
            for k in 0..n {
                let a = -2.0 * PI * m * k as f64 / n as f64;
                re += (pl[k] + pt[k]) * a.cos();
                im += (pl[k] + pt[k]) * a.sin();
            }
            let spl = spl_of(std::f64::consts::SQRT_2 * re.hypot(im) / n as f64);
            if tone.spl > 0.0 {
                assert!((spl - tone.spl).abs() < 0.01, "harmonic {}: direct {spl} phase {}", i + 1, tone.spl);
            }
        }
    }

    #[test]
    fn modulated_spacing_spreads_tones() {
        let blade = plain_blade(0.066, 0.008, 0.012, 20.0, 0.1);
        let even = Rotor { blade: blade.clone(), azimuths: even_azimuths(4) };
        let modu = Rotor { blade, azimuths: modulated_azimuths(4, 0.3) };
        assert!(modu.imbalance() < 1e-9);
        let tm = ThicknessModel::new(&even, &docs().join("airfoils"), 16).unwrap();
        let air = Air::sea_level();
        let obs = Observer { distance: 1.0, theta: 135f64.to_radians() };
        let te = tonal(&even, &hover_like(&even), &tm, &air, &obs, 8);
        let tmod = tonal(&modu, &hover_like(&modu), &tm, &air, &obs, 8);
        // Even: only m = 4, 8. Modulated: the BPF tone drops and its energy spreads to m 1..3, 5..7.
        assert!(tmod[3].spl < te[3].spl - 0.5, "BPF even {} modulated {}", te[3].spl, tmod[3].spl);
        let side = [0usize, 1, 2, 4, 5, 6].iter().map(|&i| tmod[i].spl).fold(f64::MIN, f64::max);
        assert!(side > tmod[3].spl - 20.0, "side tones {side} vs BPF {}", tmod[3].spl);
        let side_even = [0usize, 1, 2, 4, 5, 6].iter().map(|&i| te[i].spl).fold(f64::MIN, f64::max);
        assert!(side_even < te[3].spl - 60.0);
    }

    #[test]
    fn axis_and_disc_plane_finite() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let perf = rpm_for_thrust(&rotor, &pol, HOVER_THRUST_N, &Air::sea_level(), &BemtOptions::default()).unwrap();
        let tm = ThicknessModel::new(&rotor, &docs().join("airfoils"), 16).unwrap();
        for theta in [0.0, PI / 2.0, PI] {
            let obs = Observer { distance: 1.0, theta };
            let tones = tonal(&rotor, &perf, &tm, &Air::sea_level(), &obs, 10);
            assert_eq!(tones.len(), 10);
            assert!(tones.iter().all(|t| t.f.is_finite() && t.spl.is_finite() && t.loading.is_finite() && t.thickness.is_finite()), "theta {theta}");
            let dba = total_dba(&tones.iter().map(|t| (t.f, t.spl)).collect::<Vec<_>>());
            assert!(dba.is_finite(), "theta {theta}: {dba}");
            for m in 1..=3 {
                assert!(gutin(&rotor, &perf, &Air::sea_level(), &obs, m).is_finite());
            }
        }
        // In the disc plane thickness noise is strong; on the axis a steady rotor is silent.
        let plane = tonal(&rotor, &perf, &tm, &Air::sea_level(), &Observer { distance: 1.0, theta: PI / 2.0 }, 3);
        let axis = tonal(&rotor, &perf, &tm, &Air::sea_level(), &Observer { distance: 1.0, theta: 0.0 }, 3);
        assert!(plane[2].thickness > 30.0, "disc plane thickness {}", plane[2].thickness);
        assert!(axis[2].spl < plane[2].spl - 40.0, "axis {} plane {}", axis[2].spl, plane[2].spl);
    }

    #[test]
    fn zero_thickness_no_thickness_noise() {
        let rotor = Rotor { blade: plain_blade(0.066, 0.008, 0.012, 20.0, 0.0), azimuths: even_azimuths(3) };
        let perf = hover_like(&rotor);
        let tm = ThicknessModel::new(&rotor, &docs().join("airfoils"), 16).unwrap();
        let obs = Observer { distance: 1.0, theta: PI / 2.0 };
        for model in [&tm, &ThicknessModel::none()] {
            let tones = tonal(&rotor, &perf, model, &Air::sea_level(), &obs, 6);
            assert!(tones.iter().all(|t| t.thickness == SPL_FLOOR_DB));
            assert!(tones[2].loading > 40.0);
            assert!((tones[2].spl - tones[2].loading).abs() < 1e-9);
        }
        // Same rotor with t/c 0.1: thickness noise appears.
        let thick = Rotor { blade: plain_blade(0.066, 0.008, 0.012, 20.0, 0.1), azimuths: even_azimuths(3) };
        let tones = tonal(&thick, &hover_like(&thick), &tm, &Air::sea_level(), &obs, 6);
        assert!(tones[2].thickness > 30.0);
    }

    /// Baseline numbers for the report: identified 51466 at hover, 1 m, 135 deg (45 deg below
    /// the disc). Run with --nocapture to read them.
    #[test]
    fn baseline_51466_hover() {
        let pol = polars();
        let air = Air::sea_level();
        let o = BemtOptions::default();
        let (rotor, _) = gemfan_51466_identified(&pol, &Motor::xing2_2306_1755(), &air, &o).unwrap();
        let perf = rpm_for_thrust(&rotor, &pol, HOVER_THRUST_N, &air, &o).unwrap();
        let tm = ThicknessModel::new(&rotor, &docs().join("airfoils"), 16).unwrap();
        let obs = Observer { distance: 1.0, theta: 135f64.to_radians() };
        let t0 = std::time::Instant::now();
        let tones = tonal(&rotor, &perf, &tm, &air, &obs, 9);
        let dt_full = t0.elapsed();
        let t1 = std::time::Instant::now();
        let fast = tonal_samples(&rotor, &perf, &tm, &air, &obs, 10, 256);
        let dt_fast = t1.elapsed();
        eprintln!("51466 identified hover: rpm {:.0}, T {:.3} N, Q {:.4} N m, Mtip {:.3}", perf.rpm, perf.thrust, perf.torque, perf.tip_mach);
        for m in 1..=3 {
            let t = &tones[3 * m - 1];
            let g = gutin(&rotor, &perf, &air, &obs, m);
            eprintln!("  BPF x{m}: f {:.1} Hz, SPL {:.2} dB (loading {:.2}, thickness {:.2}), Gutin {:.2} dB, 256-sample {:.2} dB", t.f, t.spl, t.loading, t.thickness, g, fast[3 * m - 1].spl);
        }
        let dba = total_dba(&tones.iter().map(|t| (t.f, t.spl)).collect::<Vec<_>>());
        eprintln!("  tonal total {dba:.2} dBA; timing 1024 samples {dt_full:?}, 256 samples x 10 harmonics {dt_fast:?}");
        assert!(tones[2].spl > 40.0 && tones[2].spl < 110.0);
        assert!((fast[2].spl - tones[2].spl).abs() < 0.05);
    }
}

#[cfg(test)]
mod broadband_tests {
    use super::*;
    use crate::prop::bemt::{rpm_for_thrust, BemtOptions, StationLoad};
    use crate::prop::blade::{even_azimuths, gemfan_51466_identified, Bezier4, Blade};
    use crate::prop::motor::Motor;
    use crate::prop::polar::PolarSet;
    use crate::prop::HOVER_THRUST_N;
    use std::path::PathBuf;

    fn docs() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5")
    }

    /// Kinematic viscosity and speed of sound the BPM prediction code uses by default
    /// (NASA RP-1218, appendix D, program PREDICT, DATA VISC and DATA C0).
    const BPM_NU: f64 = 1.4529e-5;
    const BPM_C0: f64 = 340.46;

    fn identified_hover() -> (Rotor, Performance, ThicknessModel) {
        let pol = PolarSet::load(&docs().join("polars.json")).unwrap();
        let air = Air::sea_level();
        let o = BemtOptions::default();
        let (rotor, _) = gemfan_51466_identified(&pol, &Motor::xing2_2306_1755(), &air, &o).unwrap();
        let perf = rpm_for_thrust(&rotor, &pol, HOVER_THRUST_N, &air, &o).unwrap();
        let tm = ThicknessModel::new(&rotor, &docs().join("airfoils"), 16).unwrap();
        (rotor, perf, tm)
    }

    fn band_index(f: f64) -> usize {
        THIRD_OCTAVE_NOMINAL.iter().position(|&x| x == f).unwrap()
    }

    /// Validation of the BPM self-noise model against the report's own tabulated predictions.
    ///
    /// Source: Brooks, Pope and Marcolini, "Airfoil Self-Noise and Prediction", NASA RP-1218,
    /// July 1989 (NTRS 19890016302), appendix D. The PDF was fetched from NTRS on 2026-11-28 and
    /// the values below were read from it, not typed from memory:
    /// - Table D2, output for the test case of figure 45(a): NACA 0012, chord 0.3048 m, span
    ///   0.4572 m, U 71.3 m/s, alpha* 1.516 deg, untripped, observer 1.22 m at Theta 90, Phi 90;
    ///   columns pressure side, suction side, separation side TBL, laminar (LBL-VS), total.
    /// - Table D3, output for the test case of figure 91: tripped, 10 equal segments of chord
    ///   0.1524 m and span 0.0305 m, U 71.3 m/s, alpha* 5.4 deg, rounded tip at alpha_TIP 7.7
    ///   deg on the last segment, same observer; columns pressure, suction, separation, tip, total.
    /// The brief's case (tripped, alpha 0, chord 0.3048 m) has no table in the report, only a
    /// figure, so it is checked by ruling R3 self-consistency: TBL-TE level changes by exactly
    /// 10 log10 of the span ratio and -20 log10 of the distance ratio, the spectral peak moves
    /// as 50 log10(U2/U1) once the displacement thickness is factored out (10 log10 delta*,
    /// Rc above 8.57e5 so K1 is flat, Dh(90, 90) = 1 at any Mach), and the peak Strouhal number
    /// f delta*_p / U lies between 0.02 and 0.06.
    #[test]
    fn bpm_naca0012_case() {
        let f = third_octave_centres();
        assert_eq!(f.len(), 24);
        let geo = BpmGeometry { r: 1.22, theta: PI / 2.0, phi: PI / 2.0 };
        // The BPM code works on the nominal centre frequencies; use them for the comparison.
        let nominal = THIRD_OCTAVE_NOMINAL.to_vec();

        // Table D2: (f, pressure, suction, separation, laminar, total).
        let d2: [(f64, f64, f64, f64, f64, f64); 8] = [
            (100.0, 20.654, 28.704, -100.000, -17.142, 29.336),
            (400.0, 39.577, 44.949, 6.266, 6.820, 46.057),
            (1000.0, 47.581, 52.106, 38.756, 22.658, 53.568),
            (2500.0, 54.074, 57.750, 51.298, 47.262, 60.167),
            (3150.0, 55.570, 57.500, 50.766, 48.959, 60.496),
            (4000.0, 56.044, 56.082, 47.711, 41.796, 59.455),
            (10000.0, 50.638, 49.614, 30.419, 20.447, 53.192),
            (20000.0, 45.436, 43.863, -0.924, 8.466, 47.731),
        ];
        let seg = BpmSegment { chord: 0.3048, span: 0.4572, u: 71.3, alpha_deg: 1.516, trip: Trip::Untripped, dstar: None, bluntness: None, tip_alpha_deg: None };
        let b = bpm_segment(&seg, &geo, BPM_NU, BPM_C0, &nominal);
        let mut worst: f64 = 0.0;
        for &(fr, p, s, a, l, tot) in &d2 {
            let i = band_index(fr);
            let total = 10.0 * [b.pressure[i], b.suction[i], b.separation[i], b.lbl[i]].iter().map(|x| 10f64.powf(x / 10.0)).sum::<f64>().log10();
            for (name, got, want) in [("p", b.pressure[i], p), ("s", b.suction[i], s), ("alpha", b.separation[i], a), ("lbl", b.lbl[i], l), ("total", total, tot)] {
                eprintln!("D2 {fr:>7} Hz {name:>5}: {got:8.3} vs {want:8.3}");
                assert!((got - want).abs() < 2.0, "D2 {fr} Hz {name}: {got} vs {want}");
                worst = worst.max((got - want).abs());
            }
        }

        // Table D3: (f, pressure, suction, separation, tip, total), 10 segments summed.
        let d3: [(f64, f64, f64, f64, f64, f64); 7] = [
            (100.0, 19.913, 43.883, -19.803, -34.005, 43.900),
            (400.0, 39.024, 55.609, 52.245, 16.940, 57.320),
            (1000.0, 46.980, 60.940, 65.719, 38.475, 67.016),
            (2500.0, 53.456, 55.775, 56.383, 50.351, 60.580),
            (4000.0, 54.799, 52.336, 45.974, 52.694, 58.443),
            (10000.0, 48.936, 44.132, -0.755, 49.955, 53.078),
            (20000.0, 43.583, 35.650, -75.275, 41.466, 46.075),
        ];
        let seg = BpmSegment { chord: 0.1524, span: 0.0305, u: 71.3, alpha_deg: 5.4, trip: Trip::Tripped, dstar: None, bluntness: None, tip_alpha_deg: Some(7.7) };
        let b = bpm_segment(&seg, &geo, BPM_NU, BPM_C0, &nominal);
        let ten = 10.0 * 10f64.log10();
        for &(fr, p, s, a, t, tot) in &d3 {
            let i = band_index(fr);
            let (gp, gs, ga, gt) = (b.pressure[i] + ten, b.suction[i] + ten, b.separation[i] + ten, b.tip[i]);
            let total = 10.0 * [gp, gs, ga, gt].iter().map(|x| 10f64.powf(x / 10.0)).sum::<f64>().log10();
            for (name, got, want) in [("p", gp, p), ("s", gs, s), ("alpha", ga, a), ("tip", gt, t), ("total", total, tot)] {
                eprintln!("D3 {fr:>7} Hz {name:>5}: {got:8.3} vs {want:8.3}");
                assert!((got - want).abs() < 2.0, "D3 {fr} Hz {name}: {got} vs {want}");
                worst = worst.max((got - want).abs());
            }
        }
        eprintln!("BPM tables D2 + D3: worst difference {worst:.3} dB");

        // R3 self-consistency on the brief's tripped alpha 0 case.
        let base = BpmSegment { chord: 0.3048, span: 0.4572, u: 71.3, alpha_deg: 0.0, trip: Trip::Tripped, dstar: None, bluntness: None, tip_alpha_deg: None };
        let b1 = bpm_segment(&base, &geo, BPM_NU, BPM_C0, &f);
        let b2 = bpm_segment(&BpmSegment { span: 2.0 * base.span, ..base }, &geo, BPM_NU, BPM_C0, &f);
        let b3 = bpm_segment(&base, &BpmGeometry { r: 2.0 * geo.r, ..geo }, BPM_NU, BPM_C0, &f);
        for i in 0..f.len() {
            assert!((b2.pressure[i] - b1.pressure[i] - 10.0 * 2f64.log10()).abs() < 1e-9);
            assert!((b2.suction[i] - b1.suction[i] - 10.0 * 2f64.log10()).abs() < 1e-9);
            assert!((b1.pressure[i] - b3.pressure[i] - 20.0 * 2f64.log10()).abs() < 1e-9);
        }
        // Peak of the pressure-side spectrum on a fine continuous frequency sweep.
        let sweep: Vec<f64> = (0..3000).map(|k| 10f64.powf(1.5 + 3.5 * k as f64 / 2999.0)).collect();
        let peak = |u: f64| {
            let s = BpmSegment { u, ..base };
            let b = bpm_segment(&s, &geo, BPM_NU, BPM_C0, &sweep);
            let (k, l) = b.pressure.iter().enumerate().fold((0, f64::MIN), |a, (k, &l)| if l > a.1 { (k, l) } else { a });
            let dstar_p = bpm_dstar(&s, BPM_NU).1;
            (sweep[k] * dstar_p / u, l - 10.0 * dstar_p.log10())
        };
        let (st1, l1) = peak(71.3);
        let (st2, l2) = peak(55.5);
        eprintln!("tripped alpha 0: peak St {st1:.4} (71.3 m/s), {st2:.4} (55.5 m/s); level step {:.3} dB vs 50 log10 = {:.3} dB", l1 - l2, 50.0 * (71.3f64 / 55.5).log10());
        assert!((0.02..=0.06).contains(&st1) && (0.02..=0.06).contains(&st2));
        assert!((l1 - l2 - 50.0 * (71.3f64 / 55.5).log10()).abs() < 0.01);
    }

    /// Stall branch (alpha* >= min(gamma_0, 12.5 deg)). RP-1218 has no tabulated stall
    /// prediction (tables D2 and D3 are at alpha* 1.516 and 5.4 deg; the stall cases appear only
    /// as figures), so this is (a) a regression test that pins the separation band levels of
    /// this implementation for a fixed documented input: tripped NACA 0012, chord 0.3048 m, span
    /// 0.4572 m, U 71.3 m/s, alpha* 15 deg, observer 1.22 m at Theta 90, Phi 90, with the BPM
    /// code's nu 1.4529e-5 and c0 340.46 (values produced by this code on 2026-11-28, after
    /// tables D2 and D3 matched to 0.19 dB), and (b) physics checks: the overall separation
    /// level grows with alpha* through the switch (gamma_0 = 9.56 deg at M 0.209) up to 12.5 deg
    /// (beyond it BPM's K2 falls and so does the level), and the pressure and suction side terms
    /// vanish (`SPL_FLOOR_DB`) above the switch while they are real levels below it.
    #[test]
    fn bpm_stall_branch() {
        let geo = BpmGeometry { r: 1.22, theta: PI / 2.0, phi: PI / 2.0 };
        let f = THIRD_OCTAVE_NOMINAL.to_vec();
        let seg = |a: f64| BpmSegment { chord: 0.3048, span: 0.4572, u: 71.3, alpha_deg: a, trip: Trip::Tripped, dstar: None, bluntness: None, tip_alpha_deg: None };
        let pinned = [
            75.612, 77.153, 78.55, 78.712, 77.801, 76.205, 74.555, 72.996, 71.33, 69.524, 67.733, 65.814, 63.513, 61.244, 58.768, 55.96, 52.765,
            49.486, 45.762, 41.531, 37.203, 32.485, 26.779, 21.156,
        ];
        let b = bpm_segment(&seg(15.0), &geo, BPM_NU, BPM_C0, &f);
        for (i, (&got, &want)) in b.separation.iter().zip(&pinned).enumerate() {
            assert!((got - want).abs() < 0.01, "band {i}: {got} vs pinned {want}");
        }
        let oaspl = |v: &[f64]| 10.0 * v.iter().map(|x| 10f64.powf(x / 10.0)).sum::<f64>().log10();
        let m = 71.3 / BPM_C0;
        let switch = (23.430 * m + 4.651f64).min(12.5);
        let mut prev = f64::MIN;
        for a in [4.0, 6.0, 8.0, 9.0, 9.5, 9.6, 10.0, 11.0, 12.0, 12.5] {
            let b = bpm_segment(&seg(a), &geo, BPM_NU, BPM_C0, &f);
            let l = oaspl(&b.separation);
            assert!(l > prev, "alpha {a}: {l} after {prev}");
            prev = l;
            let sides_floored = b.pressure.iter().chain(&b.suction).all(|&x| x == SPL_FLOOR_DB);
            if a >= switch {
                assert!(sides_floored, "alpha {a} above the switch {switch}");
                assert!(bpm_outside_data(&seg(a), BPM_NU, BPM_C0).stall);
            } else {
                assert!(oaspl(&b.pressure) > 40.0 && oaspl(&b.suction) > 40.0, "alpha {a}");
            }
        }
    }

    /// Ruling R10: the identified 51466 at hover has flagged segments (inboard stall, low Re),
    /// and a lightly loaded wide-chord rotor (alpha 4 deg, Re above 4e4 everywhere, thin
    /// boundary layers) has none.
    #[test]
    fn flagged_share() {
        let (rotor, perf, tm) = identified_hover();
        let air = Air::sea_level();
        let obs = Observer { distance: 1.0, theta: 135f64.to_radians() };
        let s = spectrum(&rotor, &perf, &tm, &air, &obs);
        let flags = broadband_flags(&rotor, &perf, &air);
        let count = |f: fn(&BpmValidity) -> bool| flags.iter().filter(|v| f(v)).count();
        eprintln!(
            "51466 hover: flagged share {:.4} (stall {:.4}, low Re {:.4}); stations flagged {} (stall {}, low Re {}) of {}",
            s.broadband_flagged_share, s.broadband_stall_share, s.broadband_low_re_share, count(|v| v.outside()), count(|v| v.stall), count(|v| v.low_re), flags.len()
        );
        assert!(s.broadband_flagged_share > 0.0 && s.broadband_flagged_share <= 1.0);
        assert!(s.broadband_stall_share > 0.9, "stall share {}", s.broadband_stall_share);
        assert!(s.broadband_stall_share <= s.broadband_flagged_share + 1e-12 && s.broadband_low_re_share <= s.broadband_flagged_share + 1e-12);
        let q = quad(&s);
        assert_eq!((q.broadband_flagged_share, q.broadband_stall_share, q.broadband_low_re_share), (s.broadband_flagged_share, s.broadband_stall_share, s.broadband_low_re_share));

        // Lightly loaded wide-chord rotor: nothing flagged.
        let (light, perf) = alpha4_rotor(0.05, 24_000.0, &air);
        assert!(broadband_flags(&light, &perf, &air).iter().all(|f| !f.outside()));
        let s = spectrum(&light, &perf, &ThicknessModel::none(), &air, &obs);
        assert!(s.broadband_dba.is_finite() && s.broadband_dba > 0.0);
        assert_eq!((s.broadband_flagged_share, s.broadband_stall_share, s.broadband_low_re_share), (0.0, 0.0, 0.0));
        // Hover-size rotor (6 mm chord, 12,000 rpm, Re 5k to 34k) at alpha 4 deg: low Re only.
        let (small, perf) = alpha4_rotor(0.006, 12_000.0, &air);
        let flags = broadband_flags(&small, &perf, &air);
        assert!(flags.iter().all(|f| f.low_re && !f.stall));
        let s = spectrum(&small, &perf, &ThicknessModel::none(), &air, &obs);
        eprintln!("alpha 4 deg 5-inch size: stall share {}, low Re share {}", s.broadband_stall_share, s.broadband_low_re_share);
        assert_eq!(s.broadband_stall_share, 0.0);
        assert!((s.broadband_low_re_share - 1.0).abs() < 1e-12);
        assert!((s.broadband_flagged_share - 1.0).abs() < 1e-12);
    }

    /// Rotor of radius 66 mm, constant `chord`, 3 blades, hand-built loads at `rpm`: w = Omega r,
    /// alpha 4 deg, thin attached boundary layers (delta*/c 0.012 suction, 0.006 pressure).
    fn alpha4_rotor(chord: f64, rpm: f64, air: &Air) -> (Rotor, Performance) {
        let blade = Blade {
            radius: 0.066,
            hub_radius: 0.008,
            chord: Bezier4([chord / 0.066; 4]),
            twist: Bezier4([8.0; 4]),
            airfoil_root: 3,
            airfoil_tip: 3,
            tc_root: 0.1,
            tc_tip: 0.1,
            tc_hub: 0.0,
            root_chord_min: 0.0,
            hub_ramp_end: crate::prop::blade::HUB_BLEND_END,
            tip_start: 1.0,
            sweep_deg: 0.0,
            rake: 0.0,
            table: None,
        };
        let rotor = Rotor { blade, azimuths: even_azimuths(3) };
        let omega = rpm * PI / 30.0;
        let loads: Vec<StationLoad> = rotor
            .stations(20)
            .iter()
            .map(|st| StationLoad { r: st.r, dt: 1.0, dq: 0.02, w: omega * st.r, phi: 0.07, alpha: 4f64.to_radians(), re: 0.0, cl: 0.5, cd: 0.02, dstar_top: 0.012, dstar_bot: 0.006, extrapolated: false })
            .collect();
        let perf = Performance { rpm, thrust: 1.0, torque: 0.02, power: 0.02 * omega, ct: 0.0, cp: 0.0, fm: 0.0, tip_mach: omega * 0.066 / air.c, loads };
        (rotor, perf)
    }

    /// Doppler sign: a section moving toward the observer (in the disc plane, ahead of it along
    /// its motion) has 1 - M_r below 1, so its energy is heard higher; moving away, above 1.
    #[test]
    fn doppler_sign() {
        let (te, xe, ze, omega) = ([0.05, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], 2000.0);
        let ahead = emission_view(te, xe, ze, omega, [0.05, 1.0, 0.0], 340.3).unwrap().3;
        let behind = emission_view(te, xe, ze, omega, [0.05, -1.0, 0.0], 340.3).unwrap().3;
        assert!(ahead < 1.0 && behind > 1.0 && ((1.0 - ahead) - 100.0 / 340.3).abs() < 1e-9, "{ahead} {behind}");
    }

    #[test]
    fn third_octave_centres_exact() {
        let f = third_octave_centres();
        assert!((f[0] - 1000.0 * 10f64.powf(-1.0)).abs() < 1e-9);
        assert!((f[10] - 1000.0).abs() < 1e-9);
        assert!((f[23] - 1000.0 * 10f64.powf(1.3)).abs() < 1e-6);
        for (a, b) in f.iter().zip(THIRD_OCTAVE_NOMINAL) {
            assert!((a / b - 1.0).abs() < 0.03, "{a} vs nominal {b}");
        }
    }

    /// At 10 m every band is at least 20 dB under the 1 m band (spherical spreading), and the
    /// extra drop matches the ISO 9613-1 absorption over the 9 m between them; the rotor is
    /// not a point at 1 m, so the spreading part is allowed 1 dB.
    #[test]
    fn distance_10m_lower_than_1m() {
        let (rotor, perf, tm) = identified_hover();
        let air = Air::sea_level();
        let th = 135f64.to_radians();
        let s1 = spectrum(&rotor, &perf, &tm, &air, &Observer { distance: 1.0, theta: th });
        let s10 = spectrum(&rotor, &perf, &tm, &air, &Observer { distance: 10.0, theta: th });
        assert_eq!(s1.bands.len(), 24);
        for (a, b) in s1.bands.iter().zip(&s10.bands) {
            let drop = a.1 - b.1;
            let absorb = 9.0 * absorption_db_per_m(a.0, &air);
            assert!(drop >= 19.0 + absorb, "{} Hz drop {drop}", a.0);
            assert!((drop - 20.0 - absorb).abs() < 1.0, "{} Hz drop {drop}, absorption {absorb}", a.0);
        }
        assert!(s1.dba - s10.dba >= 19.0, "{} vs {}", s1.dba, s10.dba);
    }

    #[test]
    fn quad_adds_6db() {
        let (rotor, perf, tm) = identified_hover();
        let s = spectrum(&rotor, &perf, &tm, &Air::sea_level(), &Observer { distance: 1.0, theta: 135f64.to_radians() });
        let q = quad(&s);
        let six = 10.0 * 4f64.log10();
        assert!((q.dba - s.dba - six).abs() < 1e-9, "{} vs {}", q.dba, s.dba);
        for (a, b) in s.bands.iter().zip(&q.bands) {
            assert_eq!(a.0, b.0);
            assert!((b.1 - a.1 - six).abs() < 1e-9);
        }
        for (a, b) in s.tones.iter().zip(&q.tones) {
            assert!((b.spl - a.spl - six).abs() < 1e-9);
        }
        assert!((q.tonal_dba - s.tonal_dba - six).abs() < 1e-9);
        assert!((q.broadband_dba - s.broadband_dba - six).abs() < 1e-9);
    }

    /// Tones fold into the bands by energy, the total is the energy sum of the parts, and the
    /// LBL-VS part stays out of the total unless asked for.
    #[test]
    fn spectrum_energy_bookkeeping() {
        let (rotor, perf, tm) = identified_hover();
        let air = Air::sea_level();
        let obs = Observer { distance: 1.0, theta: 135f64.to_radians() };
        let s = spectrum(&rotor, &perf, &tm, &air, &obs);
        let e = |l: f64| 10f64.powf(l / 10.0);
        let lo = s.bands[0].0 * 10f64.powf(-0.05);
        let hi = s.bands[23].0 * 10f64.powf(0.05);
        let tone_e: f64 = s.tones.iter().filter(|t| t.f >= lo && t.f < hi).map(|t| e(t.spl)).sum();
        let band_e: f64 = s.parts.tonal.iter().map(|b| e(b.1)).sum();
        assert!((tone_e / band_e - 1.0).abs() < 1e-9, "tones {tone_e} vs bands {band_e}");
        for i in 0..24 {
            let p = &s.parts;
            let sum = e(p.tonal[i].1) + e(p.tbl_te[i].1) + e(p.separation[i].1) + e(p.tip[i].1) + e(p.bluntness[i].1);
            assert!((10.0 * sum.log10() - s.bands[i].1).abs() < 1e-9, "band {i}");
        }
        assert!((s.dba - total_dba(&s.bands)).abs() < 1e-12);
        let with = spectrum_with(&rotor, &perf, &tm, &air, &obs, &NoiseOptions { include_lbl: true, ..NoiseOptions::default() });
        assert!(with.dba >= s.dba);
        assert_eq!(with.parts.lbl_vs, s.parts.lbl_vs);
        let printed = spectrum_with(&rotor, &perf, &tm, &air, &obs, &NoiseOptions { te_thickness: TE_THICKNESS_PRINTED, ..NoiseOptions::default() });
        let blunt = |s: &Spectrum| s.parts.bluntness.iter().map(|b| e(b.1)).sum::<f64>();
        assert!(blunt(&printed) > blunt(&s));
    }

    /// Observer on the axis (both sides) and in the disc plane: every band finite.
    #[test]
    fn broadband_axis_and_plane_finite() {
        let (rotor, perf, _) = identified_hover();
        let air = Air::sea_level();
        for theta in [0.0, PI / 2.0, PI] {
            let b = broadband(&rotor, &perf, &air, &Observer { distance: 1.0, theta });
            assert_eq!(b.len(), 24);
            assert!(b.iter().all(|x| x.0.is_finite() && x.1.is_finite()), "theta {theta}: {b:?}");
            assert!(total_dba(&b).is_finite() && total_dba(&b) > 0.0, "theta {theta}");
        }
    }

    /// Baseline numbers for the report: identified 51466 at hover, 135 deg, 1 m and 10 m.
    /// Run with --nocapture. Timing of one `spectrum` call is asserted loosely (the CPU is shared).
    #[test]
    fn baseline_51466_spectrum() {
        let (rotor, perf, tm) = identified_hover();
        let air = Air::sea_level();
        eprintln!("51466 identified hover: rpm {:.0}, stations {}, blades {}", perf.rpm, perf.loads.len(), rotor.blade_count());
        for d in [1.0, 10.0] {
            let obs = Observer { distance: d, theta: 135f64.to_radians() };
            let t0 = std::time::Instant::now();
            let s = spectrum(&rotor, &perf, &tm, &air, &obs);
            let dt = t0.elapsed();
            let t1 = std::time::Instant::now();
            let _ = broadband_parts(&rotor, &perf, &air, &obs, &NoiseOptions::default());
            let dtb = t1.elapsed();
            let q = quad(&s);
            let lbl = spectrum_with(&rotor, &perf, &tm, &air, &obs, &NoiseOptions { include_lbl: true, ..NoiseOptions::default() });
            let pd = |v: &[(f64, f64)]| total_dba(v);
            eprintln!(
                "  {d} m: total {:.2} dBA (tonal {:.2}, broadband {:.2}; TBL-TE {:.2}, separation {:.2}, tip {:.2}, bluntness {:.2}, LBL-VS {:.2} not included; with LBL {:.2}); quad {:.2} dBA; spectrum {dt:?}, broadband alone {dtb:?}",
                s.dba, s.tonal_dba, s.broadband_dba, pd(&s.parts.tbl_te), pd(&s.parts.separation), pd(&s.parts.tip), pd(&s.parts.bluntness), pd(&s.parts.lbl_vs), lbl.dba, q.dba
            );
            if d == 1.0 {
                for (k, b) in s.bands.iter().enumerate() {
                    eprintln!("    {:>6} Hz: total {:6.2} tonal {:6.2} tbl {:6.2} sep {:6.2} tip {:6.2} blunt {:6.2} lbl {:6.2}", THIRD_OCTAVE_NOMINAL[k], b.1, s.parts.tonal[k].1, s.parts.tbl_te[k].1, s.parts.separation[k].1, s.parts.tip[k].1, s.parts.bluntness[k].1, s.parts.lbl_vs[k].1);
                }
            }
            assert!(s.dba.is_finite() && s.dba > 20.0 && s.dba < 110.0);
            // Wall-clock budget: skipped in CI (.github/workflows/ci.yml), run by hand on an idle Mac.
            assert!(dt.as_millis() < 500, "spectrum took {dt:?}");
        }
    }
}
