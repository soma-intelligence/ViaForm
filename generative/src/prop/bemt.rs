//! Blade element momentum theory (BEMT) for a propeller in hover or axial climb.
//!
//! Method: Ning, "A simple solution method for the blade element momentum equations with
//! guaranteed convergence", Wind Energy 17 (2014), written in the propeller convention (as in
//! CCBlade's propeller use): thrust along +axis, the air flows through the disc in the thrust's
//! opposite direction, and at radius r
//!   Vx = V (1 + a)        axial velocity through the disc (V axial speed, a axial induction)
//!   Vy = Omega r (1 - a') tangential velocity seen by the blade (a' swirl induction)
//!   tan(phi) = Vx / Vy,   alpha = theta - phi   (theta the local twist from the disc plane)
//! One unknown per station, the inflow angle phi, found by Brent's method on (0, pi/2]. The
//! polar is value continuous but not slope continuous at its table edges, so a bracketing
//! solver is used, never Newton.
//!
//! With sigma' = B c / (2 pi r), cn = cl cos(phi) - cd sin(phi), ct = cl sin(phi) + cd cos(phi)
//! and F the Prandtl loss factor, equating blade element and momentum thrust and torque gives
//!   k  = sigma' cn / (4 F sin^2 phi),   a  = k / (1 - k)
//!   kp = sigma' ct / (4 F sin phi cos phi),   a' = kp / (1 + kp),  so 1 / (1 - a') = 1 + kp
//! and Ning's residual in propeller form is
//!   R(phi) = sin(phi) / (1 + a) - (V / (Omega r)) cos(phi) / (1 - a').
//!
//! Hover limit (Ning 2014, section 3.3 idea, propeller form). The usual form fails at V = 0:
//! a = k / (1 - k) is infinite there, since V a is the finite induced velocity. Write it without
//! a or a division by V: in the momentum region 1 / (1 + a) = 1 - k, and
//! cos(phi) / (1 - a') = cos(phi) + q with q = sigma' ct / (4 F sin phi). So
//!   R(phi) = sin(phi) (1 - k) - (V / (Omega r)) (cos(phi) + q)
//! which is the same function for V > 0 and is still defined at V = 0, where it becomes
//!   R(phi) = sin(phi) - sigma' cn / (4 F sin phi) = 0,
//! the hover axial balance dT = 4 pi r rho Vx^2 F dr = B (rho/2) W^2 c cn dr with W = Vx / sin
//! phi: Vx cancels, phi is fixed by the blade alone. The velocities then follow from the swirl
//! balance, which needs no V either: Vy = Omega r cos(phi) / (cos(phi) + q), Vx = Vy tan(phi),
//! W = Omega r / (cos(phi) + q). The ideal rotor test (uniform inflow, FM near the momentum
//! value) checks this form.
//!
//! Brackets: at phi -> 0+ the residual goes to -infinity when the blade lifts (cn > 0), and at
//! phi = pi/2 it is 1 + sigma' cd / (4 F) + (V / Omega r) sigma' |cl| / (4 F) > 0 for twist below
//! 90 degrees. If a station has no sign change (deep stall corner cases), the grid point of
//! smallest |R| is kept so the output stays finite.
//!
//! High induction: Buhl's correction (Buhl, NREL/TP-500-36834, 2005) is the empirical
//! turbulent wake state of a decelerated flow, wind turbine axial induction above 0.4. In this
//! propeller convention that is a < -0.4, i.e. k < -2/3 (windmilling, V > 0 only). Climb and
//! hover never reach it; momentum theory is valid there for any a > 0.
//!
//! Loss factors (Ning 2014 eq. 15): F_tip = 2/pi acos(exp(-B (R - r) / (2 r sin phi))),
//! F_hub = 2/pi acos(exp(-B (r - Rh) / (2 Rh sin phi))), F = F_tip F_hub.
//!
//! Rotational augmentation (Snel, Houwink and Bosschers 1994): cl3d = cl + 3 (c/r)^2 (cl_2pi -
//! cl), cl_2pi = 2 pi (alpha - alpha0), on r/R < 0.8. alpha0 is the 2D zero lift angle at the
//! station's nominal Re. Guards so the root stays physical:
//! - the factor 3 (c/r)^2 is capped at 0.5 (c/r about 0.41). Snel's fit was made on wind
//!   turbine blades with c/r below about 0.5, and hub stations of a small prop reach c/r near 1,
//!   where the raw factor would pull cl to the inviscid line 2 pi alpha;
//! - cl3d is clamped to at most 1.6 times the 2D cl_max of that airfoil blend at that Re (the
//!   largest cl over the polar table's alpha grid at the clamped Re). Measured rotating root
//!   sections reach about 1.5 to 2 times the 2D cl_max (NREL Phase VI, Ronsten 1992 rotating
//!   blade pressure data, as summarised by Breton, Coton and Moe 2008); 1.6 is the conservative
//!   end, so the optimiser cannot harvest lift from wide high twist roots. The clamp never
//!   lowers the 2D cl;
//! - the correction acts for alpha - alpha0 in (0, 45 deg) with full weight to 25 deg and a
//!   cosine fade to 0 at 45 deg, and only when cl_2pi > cl. Drag is not corrected.
//!
//! Reynolds number: Re = rho W c / mu with W = Omega r / cos(phi) inside the residual (swirl
//! left out so Re is a function of phi alone, as CCBlade evaluates Re without induction). The
//! reported `re` is that value, consistent with the reported cl and cd.
//!
//! Per station loads are per blade; totals multiply by the blade count. Uneven azimuths do not
//! change steady axial loads.

use std::f64::consts::PI;

use super::blade::{Rotor, Station};
use super::polar::{Coeffs, PolarSet};
use super::Air;

/// Smallest inflow angle tried, rad. The residual is finite there (about -1e7 sigma' cn).
const PHI_MIN: f64 = 1e-7;
/// Floor of the Prandtl factor, keeps k finite at the tip.
const F_MIN: f64 = 1e-6;
/// Grid points of the fallback scan when the end points do not bracket a root.
const SCAN: usize = 200;
/// rpm bracket of `rpm_for_thrust`.
const RPM_LO: f64 = 5_000.0;
const RPM_HI: f64 = 60_000.0;

/// Solver options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BemtOptions {
    /// Radial stations (cosine spaced toward the tip), default 50.
    pub stations: usize,
    /// Prandtl tip loss, default on.
    pub tip_loss: bool,
    /// Prandtl hub loss, default on.
    pub hub_loss: bool,
    /// Snel rotational lift augmentation on r/R < 0.8, default on.
    pub rotational_3d: bool,
}

impl Default for BemtOptions {
    fn default() -> Self {
        BemtOptions { stations: 50, tip_loss: true, hub_loss: true, rotational_3d: true }
    }
}

/// Loads at one station, per blade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StationLoad {
    /// Radius, m.
    pub r: f64,
    /// Thrust per unit span, N/m, one blade.
    pub dt: f64,
    /// Torque per unit span, N m/m, one blade.
    pub dq: f64,
    /// Relative speed, m/s.
    pub w: f64,
    /// Inflow angle from the disc plane, rad.
    pub phi: f64,
    /// Angle of attack, rad.
    pub alpha: f64,
    /// Reynolds number used for the polar lookup.
    pub re: f64,
    /// Lift coefficient (with the 3D correction when on).
    pub cl: f64,
    /// Drag coefficient.
    pub cd: f64,
    /// Trailing edge displacement thickness over chord, upper surface.
    pub dstar_top: f64,
    /// Trailing edge displacement thickness over chord, lower surface.
    pub dstar_bot: f64,
    /// True when the polar lookup left the table or its confidence was low.
    pub extrapolated: bool,
}

/// Rotor performance at one operating point.
#[derive(Clone, Debug, PartialEq)]
pub struct Performance {
    pub rpm: f64,
    /// Thrust, N (all blades).
    pub thrust: f64,
    /// Shaft torque, N m.
    pub torque: f64,
    /// Shaft power, W.
    pub power: f64,
    /// CT = T / (rho n^2 D^4), n in rev/s (propeller convention).
    pub ct: f64,
    /// CP = P / (rho n^3 D^5).
    pub cp: f64,
    /// Figure of merit T^1.5 / (sqrt(2 rho A) P), A the full disc pi R^2 (hub included), so a
    /// hub that carries no thrust counts as a loss. 0 when T or P is not positive.
    pub fm: f64,
    /// sqrt((Omega R)^2 + V^2) / c.
    pub tip_mach: f64,
    /// Per station loads, hub to tip.
    pub loads: Vec<StationLoad>,
}

/// What the residual needs besides the station.
struct Ctx {
    b: f64,
    radius: f64,
    hub: f64,
    omega: f64,
    v: f64,
    rho: f64,
    mu: f64,
    tip_loss: bool,
    hub_loss: bool,
    rot3d: bool,
}

fn context(b: usize, radius: f64, hub: f64, rpm: f64, v: f64, air: &Air, o: &BemtOptions) -> Ctx {
    Ctx {
        b: b as f64,
        radius,
        hub,
        omega: rpm * PI / 30.0,
        v,
        rho: air.rho,
        mu: air.mu,
        tip_loss: o.tip_loss,
        hub_loss: o.hub_loss,
        rot3d: o.rotational_3d,
    }
}

/// Prandtl tip and hub loss (Ning 2014 eq. 15), floored at `F_MIN`.
fn prandtl(c: &Ctx, r: f64, sphi: f64) -> f64 {
    let s = sphi.abs().max(1e-12);
    let mut f = 1.0;
    if c.tip_loss {
        let x = 0.5 * c.b * (c.radius - r) / (r * s);
        f *= 2.0 / PI * (-x.max(0.0)).exp().clamp(0.0, 1.0).acos();
    }
    if c.hub_loss && c.hub > 0.0 {
        let x = 0.5 * c.b * (r - c.hub) / (c.hub * s);
        f *= 2.0 / PI * (-x.max(0.0)).exp().clamp(0.0, 1.0).acos();
    }
    f.max(F_MIN)
}

/// Buhl's high induction axial factor in the wind turbine convention (CCBlade form), for
/// k_t = sigma' cn_t / (4 F sin^2 phi) > 2/3.
fn buhl(kt: f64, f: f64) -> f64 {
    let g1 = 2.0 * f * kt - (10.0 / 9.0 - f);
    let g2 = (2.0 * f * kt - f * (4.0 / 3.0 - f)).max(0.0);
    let g3 = 2.0 * f * kt - (25.0 / 9.0 - 2.0 * f);
    if g3.abs() < 1e-6 { 1.0 - 1.0 / (2.0 * g2.sqrt().max(1e-12)) } else { (g1 - g2.sqrt()) / g3 }
}

/// Cap of the Snel factor 3 (c/r)^2.
const SNEL_FACTOR_MAX: f64 = 0.5;
/// Largest 3D lift over the 2D cl_max.
const SNEL_CLMAX_RATIO: f64 = 1.6;

/// 2D cl_max of the station's airfoil blend at `re` (clamped by the lookup): the largest cl
/// over the table's alpha grid.
fn cl_max_2d(polars: &PolarSet, airfoil: (usize, usize, f64), re: f64) -> f64 {
    let (a, b, w) = airfoil;
    polars
        .alpha_grid_deg()
        .iter()
        .map(|d| polars.eval_blend(a, b, w, re, d.to_radians()).cl)
        .fold(f64::NEG_INFINITY, f64::max)
}

/// Snel 3D lift with the guards of the module doc.
fn snel(c: &Ctx, st: &Station, polars: &PolarSet, re: f64, cl: f64, alpha: f64, alpha0: f64) -> f64 {
    if !c.rot3d || st.r / c.radius >= 0.8 {
        return cl;
    }
    let da = alpha - alpha0;
    let (full, zero) = (25f64.to_radians(), 45f64.to_radians());
    if da <= 0.0 || da >= zero {
        return cl;
    }
    let fade = if da <= full { 1.0 } else { 0.5 * (1.0 + (PI * (da - full) / (zero - full)).cos()) };
    let factor = (3.0 * (st.chord / st.r).powi(2)).min(SNEL_FACTOR_MAX);
    let gap = 2.0 * PI * da - cl;
    if gap <= 0.0 {
        return cl;
    }
    let cap = SNEL_CLMAX_RATIO * cl_max_2d(polars, st.airfoil, re);
    (cl + factor * fade * gap).min(cap.max(cl))
}

/// 2D zero lift angle at the station's nominal Re (rho Omega r c / mu), by Brent on
/// [-10, 10] deg; 0 when cl does not change sign there or when the 3D correction is off.
fn zero_lift_angle(c: &Ctx, st: &Station, polars: &PolarSet) -> f64 {
    if !c.rot3d {
        return 0.0;
    }
    let re = c.rho * c.omega * st.r * st.chord / c.mu;
    let (w0, w1, w) = st.airfoil;
    let g = |a: f64| polars.eval_blend(w0, w1, w, re, a).cl;
    let (lo, hi) = (-(10f64.to_radians()), 10f64.to_radians());
    let (glo, ghi) = (g(lo), g(hi));
    if !(glo.is_finite() && ghi.is_finite()) || glo * ghi > 0.0 {
        return 0.0;
    }
    brent(&g, lo, hi, glo, ghi, 1e-12, 0.0, 100)
}

/// Everything the residual computes at one phi.
struct Eval {
    res: f64,
    alpha: f64,
    re: f64,
    cl: f64,
    cn: f64,
    ct: f64,
    /// cos(phi) + q, so W = Omega r / den.
    den: f64,
    co: Coeffs,
}

fn evaluate(c: &Ctx, st: &Station, polars: &PolarSet, alpha0: f64, phi: f64) -> Eval {
    let (sp, cp) = phi.sin_cos();
    let omr = c.omega * st.r;
    let sigma = c.b * st.chord / (2.0 * PI * st.r);
    let alpha = st.twist - phi;
    let re = c.rho * (omr / cp.max(1e-3)) * st.chord / c.mu;
    let (w0, w1, w) = st.airfoil;
    let co = polars.eval_blend(w0, w1, w, re, alpha);
    let cl = snel(c, st, polars, re, co.cl, alpha, alpha0);
    let cn = cl * cp - co.cd * sp;
    let ct = cl * sp + co.cd * cp;
    let f = prandtl(c, st.r, sp);
    let k = sigma * cn / (4.0 * f * sp * sp);
    let q = sigma * ct / (4.0 * f * sp);
    let den = cp + q;
    let lam = c.v / omr;
    let res = if k >= -2.0 / 3.0 || c.v <= 0.0 {
        sp * (1.0 - k) - lam * den
    } else {
        let a = -buhl(-k, f);
        sp / (1.0 + a).max(1e-12) - lam * den
    };
    Eval { res, alpha, re, cl, cn, ct, den, co }
}

/// Ning's residual at `phi` (test hook and solver kernel).
fn residual(c: &Ctx, st: &Station, polars: &PolarSet, alpha0: f64, phi: f64) -> f64 {
    evaluate(c, st, polars, alpha0, phi).res
}

/// Brent's method (Brent 1973, as in Numerical Recipes `zbrent`). `fa` and `fb` must bracket a
/// root. Stops when the bracket is below `xtol` plus 2 ulp, or |f| <= `ftol`.
#[allow(clippy::too_many_arguments)]
fn brent(f: &dyn Fn(f64) -> f64, mut a: f64, mut b: f64, mut fa: f64, mut fb: f64, xtol: f64, ftol: f64, maxit: usize) -> f64 {
    let (mut c, mut fc) = (b, fb);
    let (mut d, mut e) = (b - a, b - a);
    for _ in 0..maxit {
        if (fb > 0.0 && fc > 0.0) || (fb < 0.0 && fc < 0.0) {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            a = b;
            b = c;
            c = a;
            fa = fb;
            fb = fc;
            fc = fa;
        }
        let tol1 = 2.0 * f64::EPSILON * b.abs() + 0.5 * xtol;
        let xm = 0.5 * (c - b);
        if xm.abs() <= tol1 || fb == 0.0 || fb.abs() <= ftol {
            return b;
        }
        if e.abs() >= tol1 && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (mut p, mut q);
            if a == c {
                p = 2.0 * xm * s;
                q = 1.0 - s;
            } else {
                let qq = fa / fc;
                let r = fb / fc;
                p = s * (2.0 * xm * qq * (qq - r) - (b - a) * (r - 1.0));
                q = (qq - 1.0) * (r - 1.0) * (s - 1.0);
            }
            if p > 0.0 {
                q = -q;
            }
            p = p.abs();
            let min1 = 3.0 * xm * q - (tol1 * q).abs();
            let min2 = (e * q).abs();
            if 2.0 * p < min1.min(min2) {
                e = d;
                d = p / q;
            } else {
                d = xm;
                e = d;
            }
        } else {
            d = xm;
            e = d;
        }
        a = b;
        fa = fb;
        b += if d.abs() > tol1 { d } else { tol1.copysign(xm) };
        fb = f(b);
    }
    b
}

/// Inflow angle at one station: Brent on (PHI_MIN, pi/2], else the first bracketing grid cell,
/// else the grid point of smallest |R|.
fn solve_phi(c: &Ctx, st: &Station, polars: &PolarSet, alpha0: f64) -> f64 {
    let g = |phi: f64| residual(c, st, polars, alpha0, phi);
    let (lo, hi) = (PHI_MIN, 0.5 * PI);
    let (glo, ghi) = (g(lo), g(hi));
    let ok = |x: f64| x.is_finite();
    if ok(glo) && ok(ghi) && glo * ghi <= 0.0 {
        return brent(&g, lo, hi, glo, ghi, 0.0, 0.0, 300);
    }
    let mut best = (f64::INFINITY, hi);
    let (mut x0, mut g0) = (lo, glo);
    for i in 1..=SCAN {
        let x1 = lo + (hi - lo) * i as f64 / SCAN as f64;
        let g1 = g(x1);
        if ok(g0) && ok(g1) && g0 * g1 <= 0.0 {
            return brent(&g, x0, x1, g0, g1, 0.0, 0.0, 300);
        }
        if ok(g1) && g1.abs() < best.0 {
            best = (g1.abs(), x1);
        }
        (x0, g0) = (x1, g1);
    }
    best.1
}

fn solve_station(c: &Ctx, st: &Station, polars: &PolarSet) -> StationLoad {
    let alpha0 = zero_lift_angle(c, st, polars);
    let phi = solve_phi(c, st, polars, alpha0);
    let e = evaluate(c, st, polars, alpha0, phi);
    let omr = c.omega * st.r;
    let w = if e.den > 1e-12 && (omr / e.den).is_finite() { omr / e.den } else { omr.hypot(c.v) };
    let qd = 0.5 * c.rho * w * w * st.chord;
    StationLoad {
        r: st.r,
        dt: qd * e.cn,
        dq: qd * e.ct * st.r,
        w,
        phi,
        alpha: e.alpha,
        re: e.re,
        cl: e.cl,
        cd: e.co.cd,
        dstar_top: e.co.dstar_top,
        dstar_bot: e.co.dstar_bot,
        extrapolated: e.co.extrapolated,
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_stations(st: &[Station], b: usize, radius: f64, hub: f64, polars: &PolarSet, rpm: f64, v: f64, air: &Air, o: &BemtOptions) -> Performance {
    let v = if v.is_finite() { v } else { 0.0 };
    if !(rpm.is_finite() && rpm > 0.0) {
        return Performance { rpm, thrust: 0.0, torque: 0.0, power: 0.0, ct: 0.0, cp: 0.0, fm: 0.0, tip_mach: v.abs() / air.c, loads: Vec::new() };
    }
    let c = context(b, radius, hub, rpm, v, air, o);
    let loads: Vec<StationLoad> = st.iter().map(|s| solve_station(&c, s, polars)).collect();
    let bf = b as f64;
    let thrust = bf * st.iter().zip(&loads).map(|(s, l)| l.dt * s.dr).sum::<f64>();
    let torque = bf * st.iter().zip(&loads).map(|(s, l)| l.dq * s.dr).sum::<f64>();
    let power = torque * c.omega;
    let n = rpm / 60.0;
    let d = 2.0 * radius;
    let area = PI * radius * radius;
    let fm = if thrust > 0.0 && power > 0.0 { thrust.powf(1.5) / ((2.0 * air.rho * area).sqrt() * power) } else { 0.0 };
    Performance {
        rpm,
        thrust,
        torque,
        power,
        ct: thrust / (air.rho * n * n * d.powi(4)),
        cp: power / (air.rho * n.powi(3) * d.powi(5)),
        fm,
        tip_mach: (c.omega * radius).hypot(v) / air.c,
        loads,
    }
}

/// Rotor performance at `rpm` and axial speed `v_axial` (m/s, 0 for hover).
pub fn solve(rotor: &Rotor, polars: &PolarSet, rpm: f64, v_axial: f64, air: &Air, o: &BemtOptions) -> Performance {
    let st = rotor.stations(o.stations);
    solve_stations(&st, rotor.blade_count(), rotor.blade.radius, rotor.blade.hub_radius, polars, rpm, v_axial, air, o)
}

/// Hover rpm that gives `thrust` (N): Brent on rpm in [5,000, 60,000]. Err (never a panic)
/// when the target is not positive, above the thrust at 60,000 rpm (the message names that
/// maximum) or below the thrust at 5,000 rpm.
pub fn rpm_for_thrust(rotor: &Rotor, polars: &PolarSet, thrust: f64, air: &Air, o: &BemtOptions) -> Result<Performance, String> {
    if !(thrust.is_finite() && thrust > 0.0) {
        return Err(format!("rpm_for_thrust: target thrust {thrust} N is not a positive number"));
    }
    let hi = solve(rotor, polars, RPM_HI, 0.0, air, o);
    if !(hi.thrust >= thrust) {
        return Err(format!(
            "rpm_for_thrust: {thrust:.3} N not reachable, max thrust {:.3} N at {RPM_HI} rpm",
            hi.thrust
        ));
    }
    let lo = solve(rotor, polars, RPM_LO, 0.0, air, o);
    if !(lo.thrust <= thrust) {
        return Err(format!(
            "rpm_for_thrust: {thrust:.3} N below the range, min thrust {:.3} N at {RPM_LO} rpm",
            lo.thrust
        ));
    }
    let g = |rpm: f64| solve(rotor, polars, rpm, 0.0, air, o).thrust - thrust;
    let rpm = brent(&g, RPM_LO, RPM_HI, lo.thrust - thrust, hi.thrust - thrust, 1e-7, 1e-10, 200);
    Ok(solve(rotor, polars, rpm, 0.0, air, o))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::blade::{gemfan_51466, Bezier4, Blade};
    use crate::prop::polar::Coeffs;
    use std::f64::consts::PI;
    use std::path::PathBuf;

    fn polars() -> PolarSet {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5/polars.json");
        PolarSet::load(&p).expect("polars.json loads")
    }

    fn all_finite(p: &Performance) -> bool {
        [p.thrust, p.torque, p.power, p.ct, p.cp, p.fm, p.tip_mach].iter().all(|x| x.is_finite())
            && p.loads.iter().all(|l| {
                [l.r, l.dt, l.dq, l.w, l.phi, l.alpha, l.re, l.cl, l.cd, l.dstar_top, l.dstar_bot].iter().all(|x| x.is_finite())
            })
    }

    #[test]
    fn ning_residual_converges_every_station() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let air = Air::sea_level();
        let o = BemtOptions::default();
        let st = rotor.stations(o.stations);
        for rpm in [10_000.0, 15_000.0, 20_000.0, 25_000.0, 30_000.0] {
            let p = solve(&rotor, &pol, rpm, 0.0, &air, &o);
            assert!(all_finite(&p), "rpm {rpm}: non finite output");
            assert_eq!(p.loads.len(), st.len());
            let c = context(rotor.blade_count(), rotor.blade.radius, rotor.blade.hub_radius, rpm, 0.0, &air, &o);
            for (s, l) in st.iter().zip(&p.loads) {
                let a0 = zero_lift_angle(&c, s, &pol);
                let res = residual(&c, s, &pol, a0, l.phi);
                assert!(res.abs() < 1e-10, "rpm {rpm}, r {}: residual {res:e}", s.r);
                assert!(l.phi > 0.0 && l.phi <= 0.5 * PI);
            }
        }
    }

    #[test]
    fn thrust_scales_with_rpm_squared() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let air = Air::sea_level();
        let o = BemtOptions::default();
        let t15 = solve(&rotor, &pol, 15_000.0, 0.0, &air, &o).thrust;
        let t30 = solve(&rotor, &pol, 30_000.0, 0.0, &air, &o).thrust;
        eprintln!("51466 hover thrust: 15k rpm {t15:.4} N, 30k rpm {t30:.4} N, ratio {:.4}", t30 / t15);
        assert!(t15 > 0.0 && t30 > 0.0);
        assert!((t30 / t15 / 4.0 - 1.0).abs() < 0.08, "ratio {}", t30 / t15);
    }

    /// Ideal hover rotor: B = 2, constant chord, flat plate polar (cl = 2 pi alpha, cd = 0), no
    /// losses, no 3D correction, twist laid out so the induced velocity is a uniform v_i.
    /// With F = 1 and cd = 0 the hover equations at a station are
    ///   sigma' cl cos(phi) = 4 sin^2(phi)       (axial momentum, sigma' = B c / (2 pi r))
    ///   a' / (1 - a') = sigma' cl / (4 cos(phi)) = tan^2(phi)
    ///   tan(phi) = v_i / (Omega r (1 - a')) = lambda (1 + tan^2(phi)),  lambda = v_i / (Omega r)
    /// so tan(phi) = (1 - sqrt(1 - 4 lambda^2)) / (2 lambda), cl from the first line, and the
    /// twist is theta = cl / (2 pi) + phi. Momentum then gives FM = sqrt(A_annulus / A) less the
    /// swirl loss, about 0.988 here.
    #[test]
    fn ideal_rotor_approaches_momentum() {
        let pol = PolarSet::from_fn(
            vec!["flat".into()],
            &[1e4, 1e6],
            &(-30..=30).map(|d| (d as f64).to_radians()).collect::<Vec<_>>(),
            |_, _, a| Coeffs { cl: 2.0 * PI * a, cd: 0.0, cm: 0.0, dstar_top: 0.0, dstar_bot: 0.0, extrapolated: false },
        );
        let (radius, hub, chord, b) = (0.066, 0.15 * 0.066, 0.010, 2usize);
        let blade = Blade {
            radius,
            hub_radius: hub,
            chord: Bezier4([chord / radius; 4]),
            twist: Bezier4([10.0; 4]),
            airfoil_root: 0,
            airfoil_tip: 0,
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
        let rpm = 20_000.0;
        let omega = rpm * PI / 30.0;
        let vi = 4.0;
        let mut st = blade.stations(60);
        for s in &mut st {
            let lambda = vi / (omega * s.r);
            let phi = ((1.0 - (1.0 - 4.0 * lambda * lambda).sqrt()) / (2.0 * lambda)).atan();
            let sigma = b as f64 * s.chord / (2.0 * PI * s.r);
            let cl = 4.0 * phi.sin().powi(2) / (sigma * phi.cos());
            s.twist = cl / (2.0 * PI) + phi;
        }
        let o = BemtOptions { stations: 60, tip_loss: false, hub_loss: false, rotational_3d: false };
        let air = Air::sea_level();
        let p = solve_stations(&st, b, radius, hub, &pol, rpm, 0.0, &air, &o);
        assert!(all_finite(&p));
        // Uniform inflow check: axial velocity W sin(phi) is v_i at every station.
        for l in &p.loads {
            let vx = l.w * l.phi.sin();
            assert!((vx / vi - 1.0).abs() < 1e-6, "r {}: vx {vx}", l.r);
        }
        eprintln!("ideal rotor: T {:.4} N, P {:.3} W, FM {:.5}", p.thrust, p.power, p.fm);
        assert!(p.fm > 0.97, "FM {}", p.fm);
        assert!(p.fm < 1.0);
    }

    #[test]
    fn snel_root_lift_is_bounded() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let air = Air::sea_level();
        let o = BemtOptions::default();
        let st = rotor.stations(o.stations);
        let p = solve(&rotor, &pol, 30_000.0, 0.0, &air, &o);
        let mut worst: f64 = 0.0;
        for (s, l) in st.iter().zip(&p.loads) {
            if s.r / rotor.blade.radius < 0.8 {
                let cap = 1.6 * cl_max_2d(&pol, s.airfoil, l.re);
                worst = worst.max(l.cl / cap);
                assert!(l.cl <= cap + 1e-9, "r {}: cl {} > 1.6 cl_max {}", s.r, l.cl, cap / 1.6);
            }
        }
        eprintln!("51466 at 30k rpm: largest inboard cl / (1.6 cl_max_2d) = {worst:.4}");
    }

    #[test]
    fn tip_loss_reduces_thrust() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let air = Air::sea_level();
        let on = BemtOptions::default();
        let off = BemtOptions { tip_loss: false, ..on };
        let t_on = solve(&rotor, &pol, 20_000.0, 0.0, &air, &on).thrust;
        let t_off = solve(&rotor, &pol, 20_000.0, 0.0, &air, &off).thrust;
        eprintln!("51466 at 20k rpm: tip loss on {t_on:.4} N, off {t_off:.4} N");
        assert!(t_on < t_off, "{t_on} !< {t_off}");
    }

    #[test]
    fn unreachable_thrust_is_err() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let air = Air::sea_level();
        let o = BemtOptions::default();
        // The brief's 50 N is reached by this (estimated chord) 51466 at about 45,300 rpm, inside
        // the bracket, so the unreachable case asks for 200 N, above the 60,000 rpm maximum.
        let t_max = solve(&rotor, &pol, 60_000.0, 0.0, &air, &o).thrust;
        assert!(t_max < 200.0, "max thrust {t_max}");
        let e = rpm_for_thrust(&rotor, &pol, 200.0, &air, &o).unwrap_err();
        eprintln!("{e}");
        assert!(e.contains("max thrust"), "{e}");
        assert!(e.contains(&format!("{t_max:.3}")), "{e}");
        for bad in [0.0, -1.0, f64::NAN] {
            assert!(rpm_for_thrust(&rotor, &pol, bad, &air, &o).is_err());
        }
        let p50 = rpm_for_thrust(&rotor, &pol, 50.0, &air, &o).unwrap();
        eprintln!("51466 for 50 N: {:.0} rpm, tip Mach {:.3}", p50.rpm, p50.tip_mach);
    }

    #[test]
    fn rpm_for_hover_thrust_hits_target() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let air = Air::sea_level();
        let p = rpm_for_thrust(&rotor, &pol, crate::prop::HOVER_THRUST_N, &air, &BemtOptions::default()).unwrap();
        eprintln!("51466 hover: {:.1} rpm, {:.3} W, FM {:.3}, tip Mach {:.3}", p.rpm, p.power, p.fm, p.tip_mach);
        assert!((p.thrust - crate::prop::HOVER_THRUST_N).abs() < 1e-6, "thrust {}", p.thrust);
        assert!(p.rpm > 5_000.0 && p.rpm < 60_000.0);
        assert!(p.fm > 0.0 && p.fm < 1.0);
    }

    #[test]
    fn finite_over_rpm_range_and_coefficients_consistent() {
        let pol = polars();
        let rotor = gemfan_51466(&pol).unwrap();
        let air = Air::sea_level();
        let o = BemtOptions::default();
        for rpm in [5_000.0, 12_345.0, 40_000.0, 60_000.0] {
            for v in [0.0, 10.0] {
                let p = solve(&rotor, &pol, rpm, v, &air, &o);
                assert!(all_finite(&p), "rpm {rpm} v {v}");
                let n = rpm / 60.0;
                let d = 2.0 * rotor.blade.radius;
                assert!((p.ct - p.thrust / (air.rho * n * n * d.powi(4))).abs() < 1e-12);
                assert!((p.cp - p.power / (air.rho * n.powi(3) * d.powi(5))).abs() < 1e-12);
                let tip = rpm * PI / 30.0 * rotor.blade.radius;
                assert!((p.tip_mach - tip.hypot(v) / air.c).abs() < 1e-12);
            }
        }
        // Uneven azimuths do not change steady loads: only the count matters.
        let mut r2 = rotor.clone();
        r2.azimuths = vec![0.0, 2.0, 4.1];
        let a = solve(&rotor, &pol, 20_000.0, 0.0, &air, &o).thrust;
        let b = solve(&r2, &pol, 20_000.0, 0.0, &air, &o).thrust;
        assert_eq!(a, b);
        let off = BemtOptions { rotational_3d: false, ..o };
        let h3 = rpm_for_thrust(&rotor, &pol, crate::prop::HOVER_THRUST_N, &air, &o).unwrap();
        let h2 = rpm_for_thrust(&rotor, &pol, crate::prop::HOVER_THRUST_N, &air, &off).unwrap();
        eprintln!("hover rpm with Snel {:.0} ({:.2} W), without {:.0} ({:.2} W)", h3.rpm, h3.power, h2.rpm, h2.power);
    }
}
