//! Tonal rotor noise by the Ffowcs Williams-Hawkings equation in the time domain (Farassat
//! formulation 1A), the compact Gutin result as its check, A-weighting (IEC 61672) and
//! atmospheric absorption (ISO 9613-1).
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
use super::blade::Rotor;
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
