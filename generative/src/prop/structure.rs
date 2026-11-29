//! Blade structural check: stress, tip deflection, natural frequencies, Campbell margin and a
//! flutter screen, for a blade carrying the full-throttle loads of the blade element solver.
//!
//! Model, in plain terms:
//! - Section properties come from the real airfoil polygon at each station: the root and tip
//!   airfoils are blended with the station weight, the y coordinates are scaled so the t/c is
//!   the station's t/c, the polygon is scaled by the chord and rotated by the twist, so flap
//!   (out of the rotor plane, z) and lag (in the plane, tangential) are measured against the
//!   rotor plane. Area, centroid, second moments about the centroid (Green's theorem), the
//!   extreme-fibre distances and the polar moment Ip come from the polygon. The product of
//!   inertia I_zt is kept: a twisted section bends about its weak principal axis, so flap and
//!   lag are one coupled bending beam (see `bending_matrices`) and the stress uses the
//!   unsymmetric bending formula at the polygon vertices (see `stress_profile`). Axes: t is the
//!   tangential direction of rotation, z the thrust direction; the leading edge leads in t and
//!   sits higher than the trailing edge for a positive pitch.
//! - Torsion constant: J ~ A^4 / (40 Ip), the St-Venant estimate for a solid compact section
//!   (Roark, Formulas for Stress and Strain, solid sections; Saint-Venant 1855 approximation).
//! - Loads at full throttle: centrifugal tension N(r) = integral of rho A Omega^2 s ds from r to
//!   R. Flap moment from the thrust per unit span dt, lag moment from the tangential force per
//!   unit span dq / r, both as cantilever moments of everything outboard of the section. The
//!   centrifugal relief of the flap moment by coning and the offset of the section centroid from
//!   the pitch axis are ignored (both conservative or small).
//! - Stress: unsymmetric bending of the twisted section, sigma = N / A + [(M_f I_tt - M_l I_zt) z'
//!   - (M_l I_zz - M_f I_zt) t'] / (I_zz I_tt - I_zt^2), evaluated at every polygon vertex; the
//!   largest |sigma| (tension or compression side) is reported. The blade root is at the hub
//!   radius (the hub is a solid ring): moments are taken at the root face of each station and the
//!   section at the station centre, which is conservative inboard where the section shrinks.
//! - Frequencies: Euler-Bernoulli finite element beam, 20 equal elements, Hermite cubic shape
//!   functions, consistent mass, clamped at the hub radius, 4 dof per node (w, w', v, v'), flap
//!   and lag coupled through I_zt. Each mode is called flap-like or lag-like by its dominant
//!   kinetic energy. The
//!   centrifugal tension adds the geometric stiffness (Przemieniecki, Theory of Matrix
//!   Structural Analysis, 1968, eq. 11.31 for the axial force matrix) at the tension of each
//!   element midpoint. In lag the centrifugal softening term -Omega^2 M is added too (the
//!   in-plane displacement sits in the rotating frame, so the radial inertia force has a
//!   component along it). Torsion is a St-Venant rod, G J, with Ip as rotational inertia, plus the
//!   propeller moment (tennis racket) stiffness Omega^2 rho (I_tt - I_zz) per unit length; the
//!   Wagner (axial tension) torsion stiffening and the Coriolis coupling are ignored.
//! - Campbell margin: smallest |f_mode - k n| / f_mode over harmonics k = 1..6 and the four
//!   modes, n = rpm / 60, at full-throttle rpm. A pass needs at least 0.10.
//! - Flutter screen: reduced frequency k = omega_theta c / (2 W_75) at 0.75 R, with W the
//!   relative speed of the loads. A pass needs k >= 0.25. This is a heuristic screen, not a
//!   flutter analysis: it compares the torsion frequency to the flow time scale and nothing more.
//! - Material: the layer direction of a printed blade runs along the span, so every normal
//!   stress of this beam model is along the layers and the along-layer yield applies. The
//!   interlayer shear at the root fillet is not modelled; `PA_CF_FDM_ACROSS_LAYERS_MPA` is the
//!   across-layer value for whoever checks it.

use std::f64::consts::PI;
use std::path::Path;

use super::bemt::{Performance, StationLoad};
use super::blade::{section_point, Rotor};

/// Blade material, SI (Pa, kg/m^3) except the yield, in MPa.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub name: &'static str,
    /// Density, kg/m^3.
    pub rho: f64,
    /// Young's modulus along the span, Pa.
    pub e: f64,
    /// Shear modulus, Pa.
    pub g: f64,
    /// Yield (or strength) used for the safety factor, MPa.
    pub yield_mpa: f64,
}

/// Polycarbonate.
pub const PC: Material = Material { name: "PC", rho: 1200.0, e: 2.3e9, g: 0.83e9, yield_mpa: 60.0 };
/// PA66 with 30 % glass fibre, conditioned (the dry value is 160 MPa; conditioned is used).
pub const PA66_GF30: Material = Material { name: "PA66-GF30", rho: 1360.0, e: 9.0e9, g: 3.3e9, yield_mpa: 110.0 };
/// Carbon-filled PA, FDM printed with the layers along the span: 75 MPa along the layers.
pub const PA_CF_FDM: Material = Material { name: "PA-CF FDM", rho: 1150.0, e: 6.0e9, g: 2.2e9, yield_mpa: 75.0 };
/// Strength of the FDM material across the layers, MPa. Not used by the beam model (all its
/// normal stresses are spanwise); kept for the interlayer check at the root fillet.
pub const PA_CF_FDM_ACROSS_LAYERS_MPA: f64 = 35.0;

/// Safety factor needed.
pub const MIN_SAFETY_FACTOR: f64 = 2.0;
/// Largest tip deflection, as a fraction of the radius.
pub const MAX_TIP_DEFLECTION: f64 = 0.05;
/// Smallest Campbell margin.
pub const MIN_CAMPBELL_MARGIN: f64 = 0.10;
/// Smallest reduced frequency of the flutter screen.
pub const MIN_FLUTTER_K: f64 = 0.25;
/// Highest rotor harmonic checked.
pub const MAX_HARMONIC: usize = 6;
/// Beam elements.
const ELEMENTS: usize = 20;
/// Points per airfoil side in a section polygon.
const SIDE_POINTS: usize = 48;

/// Result of the structural check at one operating point.
#[derive(Clone, Debug, PartialEq)]
pub struct StructureReport {
    /// Worst combined normal stress along the span, MPa.
    pub max_stress_mpa: f64,
    /// Yield over the worst stress.
    pub safety_factor: f64,
    /// Static flap deflection of the tip over the radius.
    pub tip_deflection_ratio: f64,
    /// ("flap1", f), ("flap2", f), ("lag1", f), ("torsion1", f), Hz, at the check rpm.
    pub modes_hz: Vec<(String, f64)>,
    /// Smallest |f - k n| / f over k = 1..6 and the four modes.
    pub campbell_margin: f64,
    /// Flutter screen reduced frequency at 0.75 R (heuristic).
    pub flutter_k: f64,
    pub pass: bool,
}

/// Mode names, in the order of `StructureReport::modes_hz` and the rows of `campbell`.
pub const MODE_NAMES: [&str; 4] = ["flap1", "flap2", "lag1", "torsion1"];

/// Properties of one blade cross section, in the rotor frame: t tangential (in the rotor
/// plane, the direction of rotation), z out of the plane (the thrust direction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// Area, m^2.
    pub a: f64,
    /// Second moment about the centroid, int (z - zc)^2 dA, m^4. Resists z (flap) displacement.
    pub i_flap: f64,
    /// Second moment about the centroid, int (t - tc)^2 dA, m^4. Resists t (lag) displacement.
    pub i_lag: f64,
    /// Product of inertia about the centroid, int (z - zc)(t - tc) dA, m^4. Non-zero for a
    /// twisted section: it couples flap and lag.
    pub i_zt: f64,
    /// Polar moment about the centroid, m^4 (= i_flap + i_lag).
    pub ip: f64,
    /// St-Venant torsion constant, m^4.
    pub j: f64,
    /// Largest distance from the centroid in z, m.
    pub c_flap: f64,
    /// Largest distance from the centroid in t, m.
    pub c_lag: f64,
}

/// Section of a closed polygon `(t, z)` (either orientation) and its vertices relative to the
/// centroid. Err for a degenerate polygon.
pub fn polygon_section_verts(pts: &[(f64, f64)]) -> Result<(Section, Vec<(f64, f64)>), String> {
    let n = pts.len();
    if n < 3 {
        return Err("section: polygon needs 3 points".into());
    }
    let (mut a2, mut sx, mut sy) = (0.0, 0.0, 0.0);
    let (mut ixx, mut iyy, mut ixy) = (0.0, 0.0, 0.0); // about the origin: int y^2, int x^2, int x y
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        let cr = x0 * y1 - x1 * y0;
        a2 += cr;
        sx += (x0 + x1) * cr;
        sy += (y0 + y1) * cr;
        ixx += (y0 * y0 + y0 * y1 + y1 * y1) * cr;
        iyy += (x0 * x0 + x0 * x1 + x1 * x1) * cr;
        ixy += (x0 * y1 + 2.0 * x0 * y0 + 2.0 * x1 * y1 + x1 * y0) * cr;
    }
    if !(a2.abs() > 1e-30) {
        return Err("section: polygon has no area".into());
    }
    let sign = a2.signum();
    let a = 0.5 * a2 * sign;
    let (cx, cy) = (sx / (3.0 * a2), sy / (3.0 * a2));
    // Green's theorem for the moments about the origin, then the parallel axis theorem.
    let i_z = ixx / 12.0 * sign - a * cy * cy; // y is z
    let i_t = iyy / 12.0 * sign - a * cx * cx; // x is t
    let i_zt = ixy / 24.0 * sign - a * cx * cy;
    let verts: Vec<(f64, f64)> = pts.iter().map(|p| (p.0 - cx, p.1 - cy)).collect();
    let c_flap = verts.iter().map(|p| p.1.abs()).fold(0.0, f64::max);
    let c_lag = verts.iter().map(|p| p.0.abs()).fold(0.0, f64::max);
    let ip = i_z + i_t;
    Ok((Section { a, i_flap: i_z, i_lag: i_t, i_zt, ip, j: a.powi(4) / (40.0 * ip), c_flap, c_lag }, verts))
}

/// Section of a closed polygon `(t, z)`, see `polygon_section_verts`.
pub fn polygon_section(pts: &[(f64, f64)]) -> Result<Section, String> {
    polygon_section_verts(pts).map(|r| r.0)
}

/// Upper and lower surface heights on a cosine x/c grid, from a Selig `.dat`.
#[derive(Clone, Debug)]
pub(crate) struct AirfoilShape {
    pub(crate) yu: Vec<f64>,
    pub(crate) yl: Vec<f64>,
}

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

fn grid() -> Vec<f64> {
    (0..SIDE_POINTS).map(|i| 0.5 * (1.0 - (PI * i as f64 / (SIDE_POINTS - 1) as f64).cos())).collect()
}

/// Reads a Selig file (name line, then x y from the trailing edge over the top to the leading
/// edge and back along the bottom).
fn read_shape(path: &Path) -> Result<AirfoilShape, String> {
    read_shape_on(path, &grid())
}

/// As `read_shape`, sampled at the x/c values `g` (increasing, 0 to 1).
pub(crate) fn read_shape_on(path: &Path, g: &[f64]) -> Result<AirfoilShape, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("structure: cannot read {}: {e}", path.display()))?;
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
        return Err(format!("structure: {} has too few points", path.display()));
    }
    let le = (0..pts.len()).min_by(|&i, &j| pts[i].0.total_cmp(&pts[j].0)).unwrap();
    let mut upper: Vec<(f64, f64)> = pts[..=le].to_vec();
    upper.reverse();
    let lower: Vec<(f64, f64)> = pts[le..].to_vec();
    if upper.len() < 2 || lower.len() < 2 {
        return Err(format!("structure: {} is not in Selig order", path.display()));
    }
    let x0 = pts[le].0;
    let x1 = pts.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    let side = |s: &[(f64, f64)]| -> (Vec<f64>, Vec<f64>) {
        let mut v: Vec<(f64, f64)> = s.iter().map(|p| ((p.0 - x0) / (x1 - x0), p.1)).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().unzip()
    };
    let (xu, yu) = side(&upper);
    let (xl, yl) = side(&lower);
    Ok(AirfoilShape { yu: g.iter().map(|&x| interp(&xu, &yu, x)).collect(), yl: g.iter().map(|&x| interp(&xl, &yl, x)).collect() })
}

/// Airfoil names from `<airfoils>/../polars.json`, in `PolarSet::names()` order.
pub(crate) fn airfoil_names(airfoils: &Path) -> Result<Vec<String>, String> {
    let polars = airfoils.parent().unwrap_or(airfoils).join("polars.json");
    let text = std::fs::read_to_string(&polars).map_err(|e| format!("structure: cannot read {}: {e}", polars.display()))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("structure: {} is not JSON: {e}", polars.display()))?;
    Ok(v["airfoils"]
        .as_array()
        .ok_or_else(|| format!("structure: {} has no airfoils list", polars.display()))?
        .iter()
        .map(|a| a["name"].as_str().unwrap_or("").to_string())
        .collect())
}

/// The blade along its span: section properties at station centres, linear in between.
#[derive(Clone, Debug)]
pub struct Spanwise {
    /// Hub radius (the root of the beam), m.
    pub rh: f64,
    /// Tip radius, m.
    pub radius: f64,
    /// Station centres, m, increasing.
    pub r: Vec<f64>,
    /// Station widths, m.
    pub dr: Vec<f64>,
    pub sec: Vec<Section>,
    /// Section polygon vertices `(t, z)` relative to the centroid, per station, m.
    pub verts: Vec<Vec<(f64, f64)>>,
    /// Chord per station, m.
    pub chord: Vec<f64>,
}

impl Spanwise {
    /// Sections of `rotor` at `n` stations, from the airfoil files in `airfoils`. The t/c of
    /// each station is `Station::tc`, which carries the hub thickening.
    pub fn from_rotor(rotor: &Rotor, n: usize, airfoils: &Path) -> Result<Spanwise, String> {
        let names = airfoil_names(airfoils)?;
        let mut shapes: Vec<Option<AirfoilShape>> = vec![None; names.len()];
        let st = rotor.stations(n);
        for s in &st {
            for k in [s.airfoil.0, s.airfoil.1] {
                if k >= names.len() {
                    return Err(format!("structure: airfoil index {k} not among the {} names", names.len()));
                }
                if shapes[k].is_none() {
                    shapes[k] = Some(read_shape(&airfoils.join(format!("{}.dat", names[k])))?);
                }
            }
        }
        let g = grid();
        let mut sec = Vec::with_capacity(n);
        let mut verts = Vec::with_capacity(n);
        for s in &st {
            let (a, b) = (shapes[s.airfoil.0].as_ref().unwrap(), shapes[s.airfoil.1].as_ref().unwrap());
            let w = s.airfoil.2;
            let yu: Vec<f64> = (0..g.len()).map(|i| (1.0 - w) * a.yu[i] + w * b.yu[i]).collect();
            let yl: Vec<f64> = (0..g.len()).map(|i| (1.0 - w) * a.yl[i] + w * b.yl[i]).collect();
            let tmax = (0..g.len()).map(|i| yu[i] - yl[i]).fold(0.0, f64::max);
            if tmax <= 0.0 {
                return Err("structure: blended airfoil has no thickness".into());
            }
            let scale = s.tc / tmax;
            // Polygon: upper surface from the trailing edge to the leading edge, then the lower
            // surface back, in chord units, scaled by the chord, then placed in the rotor frame
            // (t, z). The leading edge leads in the direction of rotation and sits higher than
            // the trailing edge for a positive pitch beta, so the chord direction (leading edge
            // to trailing edge) is (-cos beta, -sin beta) and the upper-surface normal is
            // (-sin beta, cos beta) in (t, z).
            let place = |x: f64, y: f64| -> (f64, f64) { section_point(s.chord, s.twist, x, y * scale) };
            let mut poly: Vec<(f64, f64)> = Vec::with_capacity(2 * g.len());
            for i in (0..g.len()).rev() {
                poly.push(place(g[i], yu[i]));
            }
            for i in 1..g.len() {
                poly.push(place(g[i], yl[i]));
            }
            let (sc, v) = polygon_section_verts(&poly)?;
            sec.push(sc);
            verts.push(v);
        }
        Ok(Spanwise {
            rh: rotor.blade.hub_radius,
            radius: rotor.blade.radius,
            r: st.iter().map(|s| s.r).collect(),
            dr: st.iter().map(|s| s.dr).collect(),
            chord: st.iter().map(|s| s.chord).collect(),
            sec,
            verts,
        })
    }

    /// A constant polygon section `(t, z)` over `[rh, radius]`, for tests and quick estimates.
    pub fn prismatic(rh: f64, radius: f64, poly: &[(f64, f64)], chord: f64, n: usize) -> Spanwise {
        let dr = (radius - rh) / n as f64;
        let (sec, v) = polygon_section_verts(poly).expect("prismatic section");
        Spanwise {
            rh,
            radius,
            r: (0..n).map(|i| rh + (i as f64 + 0.5) * dr).collect(),
            dr: vec![dr; n],
            sec: vec![sec; n],
            verts: vec![v; n],
            chord: vec![chord; n],
        }
    }

    /// Section properties at radius r, linear between station centres, held at the ends.
    pub fn sec_at(&self, r: f64) -> Section {
        let n = self.r.len();
        if r <= self.r[0] {
            return self.sec[0];
        }
        if r >= self.r[n - 1] {
            return self.sec[n - 1];
        }
        let k = self.r.partition_point(|&v| v <= r).clamp(1, n - 1);
        let w = (r - self.r[k - 1]) / (self.r[k] - self.r[k - 1]);
        let (p, q) = (self.sec[k - 1], self.sec[k]);
        let l = |a: f64, b: f64| a + w * (b - a);
        Section {
            a: l(p.a, q.a),
            i_flap: l(p.i_flap, q.i_flap),
            i_lag: l(p.i_lag, q.i_lag),
            i_zt: l(p.i_zt, q.i_zt),
            ip: l(p.ip, q.ip),
            j: l(p.j, q.j),
            c_flap: l(p.c_flap, q.c_flap),
            c_lag: l(p.c_lag, q.c_lag),
        }
    }

    /// Centrifugal tension at radius r: int_r^R rho A Omega^2 s ds, N.
    pub fn tension(&self, mat: &Material, omega: f64, r: f64) -> f64 {
        if r >= self.radius {
            return 0.0;
        }
        let m = 400;
        let h = (self.radius - r) / m as f64;
        (0..m)
            .map(|i| {
                let s = r + (i as f64 + 0.5) * h;
                mat.rho * self.sec_at(s).a * omega * omega * s * h
            })
            .sum()
    }
}

/// Dense symmetric matrix as rows.
type Mat = Vec<Vec<f64>>;

/// Dofs per node of the coupled bending beam: w, w', v, v' (w along z, v along t).
const BDOF: usize = 4;

/// Coupled bending beam of both directions at once, nodes at `rh + e L`, node 0 clamped (its
/// dofs are dropped). Returns the free-dof stiffness and mass.
///
/// Strain energy of an unsymmetric section, strain eps = -(z w'' + t v''):
/// U = 1/2 E int [Izz w''^2 + 2 Izt w'' v'' + Itt v''^2] dx. With the Hermite cubic stiffness
/// `Kb` (unit EI) the element blocks are E Izz Kb (w,w), E Izt Kb (w,v and v,w), E Itt Kb (v,v).
/// The centrifugal tension T adds T/(30 L) [...] (Przemieniecki) on both blocks, the mass is
/// block diagonal (rho A), and the in-plane (v, lag) block gets -Omega^2 M: the radial
/// centrifugal force has a component along an in-plane displacement.
fn bending_matrices(sp: &Spanwise, mat: &Material, omega: f64) -> (Mat, Mat) {
    let ne = ELEMENTS;
    let nd = BDOF * (ne + 1);
    let mut k = vec![vec![0.0; nd]; nd];
    let mut m = vec![vec![0.0; nd]; nd];
    let l = (sp.radius - sp.rh) / ne as f64;
    let kb = [
        [12.0, 6.0 * l, -12.0, 6.0 * l],
        [6.0 * l, 4.0 * l * l, -6.0 * l, 2.0 * l * l],
        [-12.0, -6.0 * l, 12.0, -6.0 * l],
        [6.0 * l, 2.0 * l * l, -6.0 * l, 4.0 * l * l],
    ];
    let kgu = [
        [36.0, 3.0 * l, -36.0, 3.0 * l],
        [3.0 * l, 4.0 * l * l, -3.0 * l, -l * l],
        [-36.0, -3.0 * l, 36.0, -3.0 * l],
        [3.0 * l, -l * l, -3.0 * l, 4.0 * l * l],
    ];
    let mu = [
        [156.0, 22.0 * l, 54.0, -13.0 * l],
        [22.0 * l, 4.0 * l * l, 13.0 * l, -3.0 * l * l],
        [54.0, 13.0 * l, 156.0, -22.0 * l],
        [-13.0 * l, -3.0 * l * l, -22.0 * l, 4.0 * l * l],
    ];
    // Global dof of local Hermite dof a (0..4) in direction d (0 = w, 1 = v) of element e.
    let gd = |e: usize, d: usize, a: usize| BDOF * (e + a / 2) + 2 * d + a % 2;
    for e in 0..ne {
        let mid = sp.rh + (e as f64 + 0.5) * l;
        let s = sp.sec_at(mid);
        let t = sp.tension(mat, omega, mid);
        let rho_a = mat.rho * s.a;
        // EI blocks, direction pairs (w,w), (w,v), (v,w), (v,v).
        let ei = [[mat.e * s.i_flap, mat.e * s.i_zt], [mat.e * s.i_zt, mat.e * s.i_lag]];
        for d1 in 0..2 {
            for d2 in 0..2 {
                for a in 0..4 {
                    for b in 0..4 {
                        let mut v = ei[d1][d2] / l.powi(3) * kb[a][b];
                        if d1 == d2 {
                            v += t / (30.0 * l) * kgu[a][b];
                            let mm = rho_a * l / 420.0 * mu[a][b];
                            m[gd(e, d1, a)][gd(e, d2, b)] += mm;
                            if d1 == 1 {
                                v -= omega * omega * mm;
                            }
                        }
                        k[gd(e, d1, a)][gd(e, d2, b)] += v;
                    }
                }
            }
        }
    }
    (drop_first(&k, BDOF), drop_first(&m, BDOF))
}

/// Free-dof matrices of the torsion rod (node 0 clamped): St-Venant G J / L, rotational inertia
/// rho Ip, and the propeller moment.
///
/// Propeller (tennis racket) moment, derived: the centrifugal potential of the section is
/// -1/2 Omega^2 rho int t^2 dA (t is the distance from the rotor axis plane, the radial part
/// does not change under a twist). Twisting the section by d about the blade axis turns
/// t into t cos d + z sin d, so the second variation gives a torsional stiffness per unit
/// length of Omega^2 rho (Itt - Izz). Itt - Izz = (I_major - I_minor) cos 2 theta, theta the
/// angle of the major axis to the rotor plane: positive (stiffening) for a section near the
/// plane, zero at 45 deg, negative (softening) past it. The linear term 2 d Izt is the steady
/// propeller moment, a static load that is not part of the frequency. The Wagner term
/// (tension times Ip / A) is not modelled; it adds to the torsion stiffness, so leaving it out
/// is on the low side.
fn torsion_matrices(sp: &Spanwise, mat: &Material, omega: f64) -> (Mat, Mat) {
    let ne = ELEMENTS;
    let mut k = vec![vec![0.0; ne + 1]; ne + 1];
    let mut m = vec![vec![0.0; ne + 1]; ne + 1];
    let l = (sp.radius - sp.rh) / ne as f64;
    for e in 0..ne {
        let s = sp.sec_at(sp.rh + (e as f64 + 0.5) * l);
        let c = mat.g * s.j / l;
        let q = mat.rho * s.ip * l / 6.0;
        let kp = omega * omega * mat.rho * (s.i_lag - s.i_flap) * l / 6.0;
        for (a, b, kv, mv) in [
            (0, 0, c + 2.0 * kp, 2.0 * q),
            (0, 1, -c + kp, q),
            (1, 0, -c + kp, q),
            (1, 1, c + 2.0 * kp, 2.0 * q),
        ] {
            k[e + a][e + b] += kv;
            m[e + a][e + b] += mv;
        }
    }
    (drop_first(&k, 1), drop_first(&m, 1))
}

fn drop_first(a: &Mat, n: usize) -> Mat {
    a[n..].iter().map(|row| row[n..].to_vec()).collect()
}

/// Eigenpairs (ascending) of K x = lambda M x, M symmetric positive definite: Cholesky
/// M = L L^T, then cyclic Jacobi on C = L^-1 K L^-T, eigenvectors x = L^-T y. Returns the
/// eigenvalues and, per eigenvalue, the eigenvector (free dofs).
fn gen_eigen(k: &Mat, m: &Mat) -> (Vec<f64>, Vec<Vec<f64>>) {
    let n = k.len();
    let mut l = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let s: f64 = (0..j).map(|p| l[i][p] * l[j][p]).sum();
            l[i][j] = if i == j { (m[i][i] - s).max(1e-300).sqrt() } else { (m[i][j] - s) / l[j][j] };
        }
    }
    // Y = L^-1 K (forward substitution on columns), C = Y L^-T = (L^-1 Y^T)^T.
    let fwd = |b: &Mat| -> Mat {
        let mut y = vec![vec![0.0; n]; n];
        for c in 0..n {
            for i in 0..n {
                let s: f64 = (0..i).map(|p| l[i][p] * y[p][c]).sum();
                y[i][c] = (b[i][c] - s) / l[i][i];
            }
        }
        y
    };
    let y = fwd(k);
    let yt: Mat = (0..n).map(|i| (0..n).map(|j| y[j][i]).collect()).collect();
    let mut c = fwd(&yt);
    for i in 0..n {
        for j in 0..i {
            let v = 0.5 * (c[i][j] + c[j][i]);
            c[i][j] = v;
            c[j][i] = v;
        }
    }
    let mut v: Mat = (0..n).map(|i| (0..n).map(|j| if i == j { 1.0 } else { 0.0 }).collect()).collect();
    for _ in 0..80 {
        let off: f64 = (0..n).map(|i| (0..i).map(|j| c[i][j] * c[i][j]).sum::<f64>()).sum();
        let diag: f64 = (0..n).map(|i| c[i][i] * c[i][i]).sum();
        if off <= 1e-26 * diag.max(1e-300) {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                if c[p][q].abs() < 1e-300 {
                    continue;
                }
                let theta = (c[q][q] - c[p][p]) / (2.0 * c[p][q]);
                let t = if theta == 0.0 { 1.0 } else { theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt()) };
                let (cs, sn) = (1.0 / (t * t + 1.0).sqrt(), t / (t * t + 1.0).sqrt());
                for r in 0..n {
                    let (a, b) = (c[r][p], c[r][q]);
                    c[r][p] = cs * a - sn * b;
                    c[r][q] = sn * a + cs * b;
                    let (a, b) = (v[r][p], v[r][q]);
                    v[r][p] = cs * a - sn * b;
                    v[r][q] = sn * a + cs * b;
                }
                for r in 0..n {
                    let (a, b) = (c[p][r], c[q][r]);
                    c[p][r] = cs * a - sn * b;
                    c[q][r] = sn * a + cs * b;
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| c[a][a].total_cmp(&c[b][b]));
    let vals: Vec<f64> = order.iter().map(|&i| c[i][i]).collect();
    // x = L^-T y: back substitution.
    let vecs: Vec<Vec<f64>> = order
        .iter()
        .map(|&col| {
            let yv: Vec<f64> = (0..n).map(|r| v[r][col]).collect();
            let mut x = vec![0.0; n];
            for i in (0..n).rev() {
                let s: f64 = (i + 1..n).map(|j| l[j][i] * x[j]).sum();
                x[i] = (yv[i] - s) / l[i][i];
            }
            x
        })
        .collect();
    (vals, vecs)
}

fn hz(lambda: f64) -> f64 {
    lambda.max(0.0).sqrt() / (2.0 * PI)
}

/// Natural frequencies at one angular speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modes {
    /// flap1, flap2, lag1, torsion1, Hz (0 for a divergent mode).
    pub f: [f64; 4],
    /// True when a stiffness eigenvalue of the bending or torsion beam is zero or negative:
    /// the blade is statically unstable at this speed (centrifugal softening or propeller
    /// moment beat the elastic stiffness). Such a point never passes the Campbell check.
    pub divergent: bool,
}

/// Natural frequencies at angular speed `omega` (rad/s). The coupled bending modes are
/// classified by where their kinetic energy sits: flap-like when more of it is in the z
/// displacement w, lag-like when more is in the t displacement v. flap1 and flap2 are the two
/// lowest flap-like modes, lag1 the lowest lag-like one (the lowest 12 modes are searched; if a
/// class is short, the lowest unused modes fill in). Torsion is the lowest rod mode.
pub fn modes(sp: &Spanwise, mat: &Material, omega: f64) -> Modes {
    let (kb, mb) = bending_matrices(sp, mat, omega);
    let (vals, vecs) = gen_eigen(&kb, &mb);
    let n = kb.len();
    let share = |x: &[f64]| -> f64 {
        // Fraction of the kinetic energy in the w (z, flap) displacement.
        let (mut ew, mut ev) = (0.0, 0.0);
        for i in 0..n {
            let mx: f64 = (0..n).map(|j| mb[i][j] * x[j]).sum::<f64>() * x[i];
            if i % BDOF < 2 {
                ew += mx;
            } else {
                ev += mx;
            }
        }
        ew / (ew + ev).max(1e-300)
    };
    let take = 12.min(n);
    let (mut flap, mut lag, mut rest) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..take {
        if share(&vecs[i]) >= 0.5 {
            flap.push(i);
        } else {
            lag.push(i);
        }
    }
    let mut used: Vec<usize> = flap.iter().take(2).chain(lag.iter().take(1)).cloned().collect();
    for i in 0..take {
        if !used.contains(&i) {
            rest.push(i);
        }
    }
    while flap.len() < 2 {
        let i = rest.remove(0);
        flap.push(i);
        used.push(i);
    }
    if lag.is_empty() {
        lag.push(rest.remove(0));
    }
    let (kt, mt) = torsion_matrices(sp, mat, omega);
    let (et, _) = gen_eigen(&kt, &mt);
    Modes {
        f: [hz(vals[flap[0]]), hz(vals[flap[1]]), hz(vals[lag[0]]), hz(et[0])],
        divergent: vals[0] <= 0.0 || et[0] <= 0.0,
    }
}

/// `modes(..).f`.
pub fn mode_frequencies(sp: &Spanwise, mat: &Material, omega: f64) -> [f64; 4] {
    modes(sp, mat, omega).f
}

/// Lowest bending frequency of the coupled beam whatever its direction, Hz.
pub fn lowest_bending_hz(sp: &Spanwise, mat: &Material, omega: f64) -> f64 {
    let (kb, mb) = bending_matrices(sp, mat, omega);
    hz(gen_eigen(&kb, &mb).0[0])
}

/// Mode frequencies of `rotor` per rpm: one row per rpm, [flap1, flap2, lag1, torsion1] in Hz.
/// The brief's signature has no airfoil path; the section polygons need the airfoil files, so
/// `airfoils` is an added argument. Err when the files cannot be read.
pub fn campbell_result(rotor: &Rotor, material: &Material, airfoils: &Path, rpms: &[f64]) -> Result<Vec<Vec<f64>>, String> {
    let sp = Spanwise::from_rotor(rotor, 50, airfoils)?;
    Ok(rpms.iter().map(|&rpm| mode_frequencies(&sp, material, rpm * PI / 30.0).to_vec()).collect())
}

/// As `campbell_result`, panicking with the reason when the airfoil files cannot be read.
pub fn campbell(rotor: &Rotor, material: &Material, airfoils: &Path, rpms: &[f64]) -> Vec<Vec<f64>> {
    campbell_result(rotor, material, airfoils, rpms).unwrap_or_else(|e| panic!("{e}"))
}

/// Error when the loads are not on the stations of `sp` (same count and radii): a silent
/// mismatch would pair loads with the wrong sections.
pub fn check_loads(sp: &Spanwise, loads: &[StationLoad]) -> Result<(), String> {
    if loads.len() != sp.r.len() {
        return Err(format!("structure: {} loads for {} stations", loads.len(), sp.r.len()));
    }
    for (i, (l, r)) in loads.iter().zip(&sp.r).enumerate() {
        if (l.r - r).abs() > 1e-6 * sp.radius {
            return Err(format!("structure: load {i} at r = {} m but station at {} m", l.r, r));
        }
    }
    Ok(())
}

/// Combined normal stress in Pa at the root face of every station.
///
/// Axial: N / A, N the centrifugal tension at the root face. Bending: the cantilever moments
/// of everything outboard, Mf from the thrust per unit span dt (force along +z) and Ml from the
/// tangential force per unit span dq / r (the drag side, along -t, so Ml is negative); both
/// moments are the ones conjugate to the curvatures w'' and v''. Unsymmetric bending with the
/// product of inertia: curvatures [kz, kt] = [[Izz, Izt], [Izt, Itt]]^-1 [Mf, Ml] / E and
/// sigma_b = -E (z kz + t kt) = -[z (Itt Mf - Izt Ml) + t (Izz Ml - Izt Mf)] / (Izz Itt - Izt^2)
/// (tension positive; a +z load puts the upper fibres, z > 0, in compression). The worst
/// of N/A + sigma_b over the section polygon vertices, in magnitude (tension or compression
/// side), is returned. Section properties are those of the station (not interpolated to the
/// root face).
pub fn stress_profile(sp: &Spanwise, loads: &[StationLoad], mat: &Material, omega: f64) -> Result<Vec<f64>, String> {
    check_loads(sp, loads)?;
    let n = sp.r.len();
    Ok((0..n)
        .map(|i| {
            let b = sp.r[i] - 0.5 * sp.dr[i];
            let s = sp.sec[i];
            let nf = sp.tension(mat, omega, b);
            let (mut mf, mut ml) = (0.0, 0.0);
            for j in i..n {
                let arm = sp.r[j] - b;
                mf += loads[j].dt * sp.dr[j] * arm;
                ml -= loads[j].dq / loads[j].r.max(1e-9) * sp.dr[j] * arm;
            }
            let d = s.i_flap * s.i_lag - s.i_zt * s.i_zt;
            let axial = nf / s.a;
            sp.verts[i]
                .iter()
                .map(|&(t, z)| {
                    let sb = -(z * (s.i_lag * mf - s.i_zt * ml) + t * (s.i_flap * ml - s.i_zt * mf)) / d;
                    (axial + sb).abs()
                })
                .fold(0.0, f64::max)
        })
        .collect())
}

/// Static tip deflection out of the rotor plane (magnitude of w at the tip), in m, from the
/// coupled bending solve under the thrust (+z) and tangential (-t) loads, with the centrifugal
/// stiffening. The load per element is the load interpolated at the element midpoint.
pub fn tip_deflection(sp: &Spanwise, loads: &[StationLoad], mat: &Material, omega: f64) -> f64 {
    let (k, _) = bending_matrices(sp, mat, omega);
    let n = k.len();
    let l = (sp.radius - sp.rh) / ELEMENTS as f64;
    let at = |r: f64, get: &dyn Fn(&StationLoad) -> f64| -> f64 {
        let pts: Vec<(f64, f64)> = loads.iter().map(|s| (s.r, get(s))).collect();
        if pts.is_empty() {
            return 0.0;
        }
        if r <= pts[0].0 {
            return pts[0].1;
        }
        if r >= pts[pts.len() - 1].0 {
            return pts[pts.len() - 1].1;
        }
        let q = pts.partition_point(|p| p.0 <= r).clamp(1, pts.len() - 1);
        let w = (r - pts[q - 1].0) / (pts[q].0 - pts[q - 1].0);
        pts[q - 1].1 + w * (pts[q].1 - pts[q - 1].1)
    };
    let mut f = vec![0.0; n + BDOF];
    for e in 0..ELEMENTS {
        let mid = sp.rh + (e as f64 + 0.5) * l;
        let qz = at(mid, &|s| s.dt);
        let qt = at(mid, &|s| -s.dq / s.r.max(1e-9));
        for (d, q) in [(0, qz), (1, qt)] {
            let fe = [q * l / 2.0, q * l * l / 12.0, q * l / 2.0, -q * l * l / 12.0];
            for a in 0..4 {
                f[BDOF * (e + a / 2) + 2 * d + a % 2] += fe[a];
            }
        }
    }
    let f: Vec<f64> = f[BDOF..BDOF + n].to_vec();
    let x = solve_dense(k, f);
    x[n - BDOF].abs()
}

/// Gaussian elimination with partial pivoting.
fn solve_dense(mut a: Mat, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs())).unwrap();
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            for k in c..n {
                a[r][k] -= f * a[c][k];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|j| a[i][j] * x[j]).sum();
        x[i] = (b[i] - s) / a[i][i];
    }
    x
}

/// Smallest |f - k n| / f over the modes and k = 1..6.
pub fn campbell_margin(modes: &[f64], rpm: f64) -> f64 {
    let n = rpm / 60.0;
    let mut best = f64::INFINITY;
    for &f in modes {
        for k in 1..=MAX_HARMONIC {
            best = best.min((f - k as f64 * n).abs() / f.max(1e-9));
        }
    }
    best
}

/// Campbell margin of a mode set at `rpm`. A divergent point (zero or negative stiffness
/// eigenvalue) has no meaningful frequency and never passes: its margin is 0.
pub fn margin_of(m: &Modes, rpm: f64) -> f64 {
    if m.divergent {
        0.0
    } else {
        campbell_margin(&m.f, rpm)
    }
}

/// The pass rule.
pub fn decide(safety_factor: f64, tip_deflection_ratio: f64, campbell_margin: f64, flutter_k: f64) -> bool {
    safety_factor >= MIN_SAFETY_FACTOR
        && tip_deflection_ratio < MAX_TIP_DEFLECTION
        && campbell_margin >= MIN_CAMPBELL_MARGIN
        && flutter_k >= MIN_FLUTTER_K
}

/// Flutter screen reduced frequency at 0.75 R: omega_theta c / (2 W).
pub fn flutter_k(sp: &Spanwise, loads: &[StationLoad], f_torsion: f64) -> f64 {
    let r75 = 0.75 * sp.radius;
    let w = interp(&loads.iter().map(|l| l.r).collect::<Vec<_>>(), &loads.iter().map(|l| l.w).collect::<Vec<_>>(), r75);
    let c = interp(&sp.r, &sp.chord, r75);
    2.0 * PI * f_torsion * c / (2.0 * w.max(1e-9))
}

/// The structural check, with the error as `Err`.
pub fn check_result(rotor: &Rotor, perf: &Performance, material: &Material, airfoils: &Path) -> Result<StructureReport, String> {
    if perf.loads.is_empty() {
        return Err("structure: performance has no station loads".into());
    }
    let sp = Spanwise::from_rotor(rotor, perf.loads.len(), airfoils)?;
    let omega = perf.rpm * PI / 30.0;
    let sigma = stress_profile(&sp, &perf.loads, material, omega)?.into_iter().fold(0.0, f64::max);
    let max_stress_mpa = sigma / 1e6;
    let safety_factor = if max_stress_mpa > 0.0 { material.yield_mpa / max_stress_mpa } else { f64::INFINITY };
    let tip_deflection_ratio = tip_deflection(&sp, &perf.loads, material, omega) / sp.radius;
    let md = modes(&sp, material, omega);
    let margin = margin_of(&md, perf.rpm);
    let k = flutter_k(&sp, &perf.loads, md.f[3]);
    Ok(StructureReport {
        max_stress_mpa,
        safety_factor,
        tip_deflection_ratio,
        modes_hz: MODE_NAMES.iter().zip(md.f).map(|(n, v)| (n.to_string(), v)).collect(),
        campbell_margin: margin,
        flutter_k: k,
        pass: decide(safety_factor, tip_deflection_ratio, margin, k),
    })
}

/// The structural check at the operating point `perf` (full throttle). Panics with the reason
/// when the airfoil files cannot be read; use `check_result` to handle that.
pub fn check(rotor: &Rotor, perf: &Performance, material: &Material, airfoils: &Path) -> StructureReport {
    check_result(rotor, perf, material, airfoils).unwrap_or_else(|e| panic!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::bemt::BemtOptions;
    use crate::prop::blade::gemfan_51466_identified;
    use crate::prop::motor::{full_throttle, Motor, Supply};
    use crate::prop::polar::PolarSet;
    use crate::prop::Air;
    use std::path::PathBuf;

    fn docs() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5")
    }

    /// A rectangle b wide (tangential) and h thick (z), as a polygon, turned by `deg` in the (t, z) plane.
    fn rect_poly(b: f64, h: f64, deg: f64) -> Vec<(f64, f64)> {
        let (s, c) = deg.to_radians().sin_cos();
        [(0.0, 0.0), (b, 0.0), (b, h), (0.0, h)].iter().map(|&(t, z)| (t * c - z * s, t * s + z * c)).collect()
    }

    fn rect(b: f64, h: f64) -> Section {
        polygon_section(&rect_poly(b, h, 0.0)).unwrap()
    }

    fn prism_at(deg: f64) -> (Spanwise, Material) {
        (Spanwise::prismatic(0.01, 0.1, &rect_poly(8e-3, 1.5e-3, deg), 8e-3, 40), PC)
    }

    fn prism() -> (Spanwise, Material) {
        prism_at(0.0)
    }

    fn no_load(r: f64) -> StationLoad {
        StationLoad { r, dt: 0.0, dq: 0.0, w: 0.0, phi: 0.0, alpha: 0.0, re: 0.0, cl: 0.0, cd: 0.0, dstar_top: 0.0, dstar_bot: 0.0, extrapolated: false }
    }

    #[test]
    fn rectangle_section_closed_form() {
        let s = rect(8e-3, 1.5e-3);
        assert!((s.a - 12e-6).abs() < 1e-12);
        assert!((s.i_flap - 8e-3 * 1.5e-3f64.powi(3) / 12.0).abs() / s.i_flap < 1e-9);
        assert!((s.i_lag - 1.5e-3 * 8e-3f64.powi(3) / 12.0).abs() / s.i_lag < 1e-9);
        assert!((s.c_flap - 0.75e-3).abs() < 1e-12 && (s.c_lag - 4e-3).abs() < 1e-12);
        // Reversed orientation gives the same section.
        let r = polygon_section(&[(0.0, 0.0), (0.0, 1.5e-3), (8e-3, 1.5e-3), (8e-3, 0.0)]).unwrap();
        assert!((r.a - s.a).abs() < 1e-15 && (r.i_flap - s.i_flap).abs() < 1e-18);
        assert!(s.i_zt.abs() < 1e-20, "a rectangle has no product of inertia");
        // Turned by 30 deg: Izz = Ia cos^2 + Ib sin^2 on the weak axis side, Izt = (Ia - Ib) sin cos.
        let (ib, ia) = (s.i_flap, s.i_lag);
        let q = polygon_section(&rect_poly(8e-3, 1.5e-3, 30.0)).unwrap();
        let (sn, cs) = 30f64.to_radians().sin_cos();
        assert!((q.i_flap - (ib * cs * cs + ia * sn * sn)).abs() / q.i_flap < 1e-9);
        assert!((q.i_lag - (ia * cs * cs + ib * sn * sn)).abs() / q.i_lag < 1e-9);
        assert!(q.i_zt > 0.0, "positive pitch gives positive I_zt in this convention");
        assert!((q.i_zt.abs() - (ia - ib) * sn * cs).abs() / q.i_zt.abs() < 1e-9, "{} vs {}", q.i_zt, (ia - ib) * sn * cs);
        assert!((q.ip - s.ip).abs() / s.ip < 1e-9);
    }

    #[test]
    fn uniform_cantilever_frequency() {
        let (sp, mat) = prism();
        let s = sp.sec[0];
        let l = sp.radius - sp.rh;
        let f_ref = 1.875_104_07f64.powi(2) * (mat.e * s.i_flap / (mat.rho * s.a * l.powi(4))).sqrt() / (2.0 * PI);
        let f = mode_frequencies(&sp, &mat, 0.0);
        assert!((f[0] - f_ref).abs() / f_ref < 0.01, "flap1 {} vs {}", f[0], f_ref);
        let f2_ref = 4.694_091_13f64.powi(2) * (mat.e * s.i_flap / (mat.rho * s.a * l.powi(4))).sqrt() / (2.0 * PI);
        assert!((f[1] - f2_ref).abs() / f2_ref < 0.01, "flap2 {} vs {}", f[1], f2_ref);
        // Torsion of a prismatic rod: f = (1/4L) sqrt(G J / (rho Ip)).
        let t_ref = (mat.g * s.j / (mat.rho * s.ip)).sqrt() / (4.0 * l);
        assert!((f[3] - t_ref).abs() / t_ref < 0.01, "torsion {} vs {}", f[3], t_ref);
    }

    #[test]
    fn centrifugal_stress_closed_form() {
        let (sp, mat) = prism();
        let omega = 2500.0;
        let s = sp.sec[0];
        for r in [0.01, 0.04, 0.08] {
            let want = mat.rho * omega * omega * (sp.radius.powi(2) - r * r) / 2.0;
            let got = sp.tension(&mat, omega, r) / s.a;
            assert!((got - want).abs() / want < 0.01, "r {r}: {got} vs {want}");
        }
        // And through the stress profile with no aerodynamic load.
        let loads: Vec<StationLoad> = sp.r.iter().map(|&r| no_load(r)).collect();
        let prof = stress_profile(&sp, &loads, &mat, omega).unwrap();
        let want = mat.rho * omega * omega * (sp.radius.powi(2) - sp.rh.powi(2)) / 2.0;
        assert!((prof[0] - want).abs() / want < 0.01, "{} vs {}", prof[0], want);
    }

    #[test]
    fn centrifugal_stiffening_raises_flap() {
        let (sp, mat) = prism();
        let f0 = mode_frequencies(&sp, &mat, 0.0)[0];
        let mut ks = Vec::new();
        for omega in [1500.0, 2500.0, 3500.0] {
            let f = mode_frequencies(&sp, &mat, omega)[0];
            assert!(f > f0);
            ks.push(((2.0 * PI * f).powi(2) - (2.0 * PI * f0).powi(2)) / (omega * omega));
        }
        // Southwell: omega_n^2 = omega_0^2 + K Omega^2, K > 1 (about 1.19 for a hinge at the axis,
        // more with a hub offset), and constant in Omega.
        for k in &ks {
            assert!(*k > 1.0 && *k < 2.5, "K {k}");
        }
        assert!((ks[0] - ks[2]).abs() / ks[0] < 0.08, "{ks:?}");
        // Lag stiffens less than flap (the centrifugal softening term).
        let omega = 3000.0;
        let f = mode_frequencies(&sp, &mat, omega);
        let sp_lag_f0 = mode_frequencies(&sp, &mat, 0.0)[2];
        let k_lag = ((2.0 * PI * f[2]).powi(2) - (2.0 * PI * sp_lag_f0).powi(2)) / (omega * omega);
        assert!(k_lag < ks[1], "lag K {k_lag} vs flap {}", ks[1]);
    }

    #[test]
    fn twisted_plate_bends_about_weak_axis() {
        let (sp0, mat) = prism_at(0.0);
        let s = sp0.sec[0];
        let l = sp0.radius - sp0.rh;
        let f_weak = 1.875_104_07f64.powi(2) * (mat.e * s.i_flap.min(s.i_lag) / (mat.rho * s.a * l.powi(4))).sqrt() / (2.0 * PI);
        // At 0 deg the plate is flat: the first flap mode is the weak-axis cantilever.
        let m0 = modes(&sp0, &mat, 0.0);
        assert!((m0.f[0] - f_weak).abs() / f_weak < 0.02, "flat flap1 {} vs {}", m0.f[0], f_weak);
        // Turned 45 deg (and 15 deg): the lowest bending frequency is still the weak-axis one,
        // which a model with only I_zz in the flap direction would put 2.3x higher.
        for deg in [15.0, 45.0, 75.0] {
            let (sp, _) = prism_at(deg);
            let f = lowest_bending_hz(&sp, &mat, 0.0);
            assert!((f - f_weak).abs() / f_weak < 0.02, "{deg} deg: {f} vs {f_weak}");
            let naive = 1.875_104_07f64.powi(2) * (mat.e * sp.sec[0].i_flap / (mat.rho * sp.sec[0].a * l.powi(4))).sqrt() / (2.0 * PI);
            if deg == 45.0 {
                assert!(naive > 1.5 * f_weak, "the uncoupled estimate would be wrong here");
            }
        }
    }

    #[test]
    fn twisted_stress_uses_product_of_inertia() {
        // A plate at 45 deg under a pure thrust load: the section bends about its weak axis, so
        // the peak fibre stress is that of the weak axis bending moment component, far above
        // the I_zz estimate of the same load.
        let (sp, mat) = prism_at(45.0);
        let loads: Vec<StationLoad> = sp.r.iter().map(|&r| StationLoad { dt: 10.0, ..no_load(r) }).collect();
        let sig = stress_profile(&sp, &loads, &mat, 0.0).unwrap()[0];
        let s = sp.sec[0];
        let mf = 10.0 * (sp.radius - sp.rh).powi(2) / 2.0;
        let naive = mf * s.c_flap / s.i_flap;
        assert!(sig > 1.5 * naive, "{sig} vs naive {naive}");
        // Flat plate (0 deg): equals M c / I.
        let (sp0, _) = prism_at(0.0);
        let s0 = sp0.sec[0];
        let sig0 = stress_profile(&sp0, &loads, &mat, 0.0).unwrap()[0];
        assert!((sig0 - mf * s0.c_flap / s0.i_flap).abs() / sig0 < 1e-6);
    }

    #[test]
    fn torsion_propeller_moment_stiffens_flat_section() {
        let (sp, mat) = prism_at(0.0);
        let s = sp.sec[0];
        let f0 = modes(&sp, &mat, 0.0).f[3];
        for omega in [1000.0, 2000.0] {
            let f = modes(&sp, &mat, omega).f[3];
            let want = (f0 * f0 + omega * omega * (s.i_lag - s.i_flap) / s.ip / (4.0 * PI * PI)).sqrt();
            assert!(f > f0 && (f - want).abs() / want < 0.03, "omega {omega}: {f} vs {want}");
        }
        // Past 45 deg the same plate is softened.
        let (sp90, _) = prism_at(90.0);
        assert!(modes(&sp90, &mat, 2000.0).f[3] < modes(&sp90, &mat, 0.0).f[3]);
    }

    #[test]
    fn divergent_mode_never_passes_campbell() {
        // A plate standing on edge (90 deg), soft in shear, spun very fast: the propeller moment
        // beats the torsion stiffness.
        let (sp, mut mat) = prism_at(90.0);
        mat.g = 1e6;
        let omega = 1e5;
        let m = modes(&sp, &mat, omega);
        assert!(m.divergent, "{m:?}");
        assert_eq!(margin_of(&m, omega * 30.0 / PI), 0.0);
        // The same blade at rest is fine.
        let ok = modes(&sp, &PC, 0.0);
        assert!(!ok.divergent && margin_of(&ok, 1.0) > 0.0);
    }

    #[test]
    fn mismatched_loads_are_an_error() {
        let (sp, mat) = prism();
        let mut loads: Vec<StationLoad> = sp.r.iter().map(|&r| no_load(r)).collect();
        assert!(stress_profile(&sp, &loads, &mat, 100.0).is_ok());
        loads[3].r += 1e-3;
        assert!(stress_profile(&sp, &loads, &mat, 100.0).unwrap_err().contains("load 3"));
        loads.pop();
        assert!(stress_profile(&sp, &loads, &mat, 100.0).is_err());
    }

    #[test]
    fn pass_rule() {
        assert!(decide(2.0, 0.049, 0.10, 0.25));
        assert!(!decide(1.99, 0.01, 0.5, 1.0), "safety factor");
        assert!(!decide(3.0, 0.05, 0.5, 1.0), "tip deflection");
        assert!(!decide(3.0, 0.01, 0.099, 1.0), "campbell");
        assert!(!decide(3.0, 0.01, 0.5, 0.249), "flutter");
        // Campbell margin: a mode sitting on 2P has margin 0, one 20 % off any harmonic has 0.2.
        assert!(campbell_margin(&[800.0], 24_000.0) < 1e-12);
        let n = 400.0;
        let f = 1.5 * n; // halfway between 1P and 2P
        assert!((campbell_margin(&[f], 24_000.0) - (0.5 * n) / f).abs() < 1e-9);
    }

    #[test]
    fn identified_51466_all_materials() {
        let pol = PolarSet::load(&docs().join("polars.json")).unwrap();
        let (air, o, motor) = (Air::sea_level(), BemtOptions::default(), Motor::xing2_2306_1755());
        let (rotor, _) = gemfan_51466_identified(&pol, &motor, &air, &o).unwrap();
        let op = full_throttle(&rotor, &pol, &motor, &Supply::Fixed(24.0), &air, &o).unwrap();
        let af = docs().join("airfoils");
        let mut prev_f = 0.0;
        for mat in [PC, PA_CF_FDM, PA66_GF30] {
            let r = check(&rotor, &op.perf, &mat, &af);
            println!("{} rpm {:.0}: {r:#?}", mat.name, op.perf.rpm);
            assert!(r.max_stress_mpa.is_finite() && r.max_stress_mpa > 0.0);
            assert!(r.tip_deflection_ratio.is_finite() && r.flutter_k.is_finite());
            assert!(r.modes_hz.iter().all(|m| m.1.is_finite() && m.1 > 0.0));
            assert_eq!(r.pass, decide(r.safety_factor, r.tip_deflection_ratio, r.campbell_margin, r.flutter_k));
            assert!((r.safety_factor * r.max_stress_mpa - mat.yield_mpa).abs() < 1e-6);
            assert_eq!(r.modes_hz.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(), MODE_NAMES);
            // The campbell sweep at the check rpm agrees with the report.
            let c = campbell(&rotor, &mat, &af, &[op.perf.rpm]);
            assert!((c[0][0] - r.modes_hz[0].1).abs() / c[0][0] < 0.02);
            if mat.name == "PC" {
                prev_f = r.modes_hz[0].1;
            } else if mat.name == "PA66-GF30" {
                assert!(r.modes_hz[0].1 > prev_f, "stiffer material, higher flap1");
            }
        }
        // Frequencies rise with rpm.
        let c = campbell(&rotor, &PC, &af, &[5_000.0, 15_000.0, 30_000.0]);
        assert!(c[0][0] < c[1][0] && c[1][0] < c[2][0]);
    }
}
