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
//!   inertia is dropped: flap and lag are treated as uncoupled beams.
//! - Torsion constant: J ~ A^4 / (40 Ip), the St-Venant estimate for a solid compact section
//!   (Roark, Formulas for Stress and Strain, solid sections; Saint-Venant 1855 approximation).
//! - Loads at full throttle: centrifugal tension N(r) = integral of rho A Omega^2 s ds from r to
//!   R. Flap moment from the thrust per unit span dt, lag moment from the tangential force per
//!   unit span dq / r, both as cantilever moments of everything outboard of the section. The
//!   centrifugal relief of the flap moment by coning and the offset of the section centroid from
//!   the pitch axis are ignored (both conservative or small).
//! - Stress: sigma = N / A + |M_flap| c_flap / I_flap + |M_lag| c_lag / I_lag at the worst fibre.
//!   The three terms are added as magnitudes, so the corner fibre is assumed to carry the peak
//!   of each term at once: a conservative sum. The blade root is at the hub radius (the hub is a
//!   solid ring), so the first station is checked at r = hub radius.
//! - Frequencies: Euler-Bernoulli finite element beam, 20 equal elements, Hermite cubic shape
//!   functions, consistent mass, clamped at the hub radius. Flap and lag are uncoupled. The
//!   centrifugal tension adds the geometric stiffness (Przemieniecki, Theory of Matrix
//!   Structural Analysis, 1968, eq. 11.31 for the axial force matrix) at the tension of each
//!   element midpoint. In lag the centrifugal softening term -Omega^2 M is added too (the
//!   in-plane displacement sits in the rotating frame, so the radial inertia force has a
//!   component along it). Torsion is a St-Venant rod, G J, with Ip as rotational inertia; the
//!   propeller moment (tennis racket term) and the Coriolis coupling are ignored.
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
use super::blade::Rotor;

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

/// Properties of one blade cross section, in the rotor frame (z out of plane, t tangential).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// Area, m^2.
    pub a: f64,
    /// Second moment about the centroid for flap bending, int (z - zc)^2 dA, m^4.
    pub i_flap: f64,
    /// Second moment for lag bending, int (t - tc)^2 dA, m^4.
    pub i_lag: f64,
    /// Polar moment about the centroid, m^4 (= i_flap + i_lag).
    pub ip: f64,
    /// St-Venant torsion constant, m^4.
    pub j: f64,
    /// Largest distance from the centroid in z, m.
    pub c_flap: f64,
    /// Largest distance from the centroid in t, m.
    pub c_lag: f64,
}

/// Section of a closed polygon `(t, z)` (either orientation). Err for a degenerate polygon.
pub fn polygon_section(pts: &[(f64, f64)]) -> Result<Section, String> {
    let n = pts.len();
    if n < 3 {
        return Err("section: polygon needs 3 points".into());
    }
    let (mut a2, mut sx, mut sy) = (0.0, 0.0, 0.0);
    let (mut ixx, mut iyy) = (0.0, 0.0); // about the origin: int y^2, int x^2
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        let cr = x0 * y1 - x1 * y0;
        a2 += cr;
        sx += (x0 + x1) * cr;
        sy += (y0 + y1) * cr;
        ixx += (y0 * y0 + y0 * y1 + y1 * y1) * cr;
        iyy += (x0 * x0 + x0 * x1 + x1 * x1) * cr;
    }
    if !(a2.abs() > 1e-30) {
        return Err("section: polygon has no area".into());
    }
    let sign = a2.signum();
    let a = 0.5 * a2 * sign;
    let (cx, cy) = (sx / (3.0 * a2), sy / (3.0 * a2));
    // Green: int y^2 dA = (1/12) sum (...) cross, then the parallel axis theorem.
    let i_z = ixx / 12.0 * sign - a * cy * cy; // about the centroid, y is z
    let i_t = iyy / 12.0 * sign - a * cx * cx;
    let c_flap = pts.iter().map(|p| (p.1 - cy).abs()).fold(0.0, f64::max);
    let c_lag = pts.iter().map(|p| (p.0 - cx).abs()).fold(0.0, f64::max);
    let ip = i_z + i_t;
    Ok(Section { a, i_flap: i_z, i_lag: i_t, ip, j: a.powi(4) / (40.0 * ip), c_flap, c_lag })
}

/// Upper and lower surface heights on a cosine x/c grid, from a Selig `.dat`.
#[derive(Clone, Debug)]
struct AirfoilShape {
    yu: Vec<f64>,
    yl: Vec<f64>,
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
    let g = grid();
    Ok(AirfoilShape { yu: g.iter().map(|&x| interp(&xu, &yu, x)).collect(), yl: g.iter().map(|&x| interp(&xl, &yl, x)).collect() })
}

/// Airfoil names from `<airfoils>/../polars.json`, in `PolarSet::names()` order.
fn airfoil_names(airfoils: &Path) -> Result<Vec<String>, String> {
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
    /// Chord per station, m.
    pub chord: Vec<f64>,
}

impl Spanwise {
    /// Sections of `rotor` at `n` stations, from the airfoil files in `airfoils`.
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
            // surface back, in chord units, then scaled by the chord and rotated by the twist.
            let (sb, cb) = s.twist.sin_cos();
            let place = |x: f64, y: f64| -> (f64, f64) {
                let (xc, yc) = (x * s.chord, y * scale * s.chord);
                (xc * cb - yc * sb, xc * sb + yc * cb)
            };
            let mut poly: Vec<(f64, f64)> = Vec::with_capacity(2 * g.len());
            for i in (0..g.len()).rev() {
                poly.push(place(g[i], yu[i]));
            }
            for i in 1..g.len() {
                poly.push(place(g[i], yl[i]));
            }
            sec.push(polygon_section(&poly)?);
        }
        Ok(Spanwise {
            rh: rotor.blade.hub_radius,
            radius: rotor.blade.radius,
            r: st.iter().map(|s| s.r).collect(),
            dr: st.iter().map(|s| s.dr).collect(),
            chord: st.iter().map(|s| s.chord).collect(),
            sec,
        })
    }

    /// A constant section over `[rh, radius]`, for tests and quick estimates.
    pub fn prismatic(rh: f64, radius: f64, sec: Section, chord: f64, n: usize) -> Spanwise {
        let dr = (radius - rh) / n as f64;
        Spanwise {
            rh,
            radius,
            r: (0..n).map(|i| rh + (i as f64 + 0.5) * dr).collect(),
            dr: vec![dr; n],
            sec: vec![sec; n],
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
        Section { a: l(p.a, q.a), i_flap: l(p.i_flap, q.i_flap), i_lag: l(p.i_lag, q.i_lag), ip: l(p.ip, q.ip), j: l(p.j, q.j), c_flap: l(p.c_flap, q.c_flap), c_lag: l(p.c_lag, q.c_lag) }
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

#[derive(Clone, Copy, PartialEq)]
enum Bend {
    Flap,
    Lag,
}

/// Dense symmetric matrix as rows.
type Mat = Vec<Vec<f64>>;

/// Free-dof stiffness and mass of the bending beam (node 0 clamped: its two dofs are dropped).
fn bending_matrices(sp: &Spanwise, mat: &Material, omega: f64, which: Bend, geometric: bool) -> (Mat, Mat) {
    let ne = ELEMENTS;
    let nd = 2 * (ne + 1);
    let mut k = vec![vec![0.0; nd]; nd];
    let mut m = vec![vec![0.0; nd]; nd];
    let l = (sp.radius - sp.rh) / ne as f64;
    for e in 0..ne {
        let mid = sp.rh + (e as f64 + 0.5) * l;
        let s = sp.sec_at(mid);
        let ei = mat.e * if which == Bend::Flap { s.i_flap } else { s.i_lag };
        let rho_a = mat.rho * s.a;
        let t = if geometric { sp.tension(mat, omega, mid) } else { 0.0 };
        let c = ei / l.powi(3);
        let ke = [
            [12.0 * c, 6.0 * l * c, -12.0 * c, 6.0 * l * c],
            [6.0 * l * c, 4.0 * l * l * c, -6.0 * l * c, 2.0 * l * l * c],
            [-12.0 * c, -6.0 * l * c, 12.0 * c, -6.0 * l * c],
            [6.0 * l * c, 2.0 * l * l * c, -6.0 * l * c, 4.0 * l * l * c],
        ];
        let g = t / (30.0 * l);
        let kg = [
            [36.0 * g, 3.0 * l * g, -36.0 * g, 3.0 * l * g],
            [3.0 * l * g, 4.0 * l * l * g, -3.0 * l * g, -l * l * g],
            [-36.0 * g, -3.0 * l * g, 36.0 * g, -3.0 * l * g],
            [3.0 * l * g, -l * l * g, -3.0 * l * g, 4.0 * l * l * g],
        ];
        let q = rho_a * l / 420.0;
        let me = [
            [156.0 * q, 22.0 * l * q, 54.0 * q, -13.0 * l * q],
            [22.0 * l * q, 4.0 * l * l * q, 13.0 * l * q, -3.0 * l * l * q],
            [54.0 * q, 13.0 * l * q, 156.0 * q, -22.0 * l * q],
            [-13.0 * l * q, -3.0 * l * l * q, -22.0 * l * q, 4.0 * l * l * q],
        ];
        let soft = if which == Bend::Lag { omega * omega } else { 0.0 };
        for a in 0..4 {
            for b in 0..4 {
                k[2 * e + a][2 * e + b] += ke[a][b] + kg[a][b] - soft * me[a][b];
                m[2 * e + a][2 * e + b] += me[a][b];
            }
        }
    }
    (drop_first(&k, 2), drop_first(&m, 2))
}

/// Free-dof matrices of the torsion rod (node 0 clamped).
fn torsion_matrices(sp: &Spanwise, mat: &Material) -> (Mat, Mat) {
    let ne = ELEMENTS;
    let mut k = vec![vec![0.0; ne + 1]; ne + 1];
    let mut m = vec![vec![0.0; ne + 1]; ne + 1];
    let l = (sp.radius - sp.rh) / ne as f64;
    for e in 0..ne {
        let s = sp.sec_at(sp.rh + (e as f64 + 0.5) * l);
        let c = mat.g * s.j / l;
        let q = mat.rho * s.ip * l / 6.0;
        for (a, b, kv, mv) in [(0, 0, c, 2.0 * q), (0, 1, -c, q), (1, 0, -c, q), (1, 1, c, 2.0 * q)] {
            k[e + a][e + b] += kv;
            m[e + a][e + b] += mv;
        }
    }
    (drop_first(&k, 1), drop_first(&m, 1))
}

fn drop_first(a: &Mat, n: usize) -> Mat {
    a[n..].iter().map(|row| row[n..].to_vec()).collect()
}

/// Eigenvalues (ascending) of K x = lambda M x, M symmetric positive definite: Cholesky
/// M = L L^T, then cyclic Jacobi on L^-1 K L^-T.
fn gen_eigenvalues(k: &Mat, m: &Mat) -> Vec<f64> {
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
    for _ in 0..60 {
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
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let (cs, sn) = (1.0 / (t * t + 1.0).sqrt(), t / (t * t + 1.0).sqrt());
                for r in 0..n {
                    let (a, b) = (c[r][p], c[r][q]);
                    c[r][p] = cs * a - sn * b;
                    c[r][q] = sn * a + cs * b;
                }
                for r in 0..n {
                    let (a, b) = (c[p][r], c[q][r]);
                    c[p][r] = cs * a - sn * b;
                    c[q][r] = sn * a + cs * b;
                }
            }
        }
    }
    let mut ev: Vec<f64> = (0..n).map(|i| c[i][i]).collect();
    ev.sort_by(|a, b| a.total_cmp(b));
    ev
}

fn hz(lambda: f64) -> f64 {
    lambda.max(0.0).sqrt() / (2.0 * PI)
}

/// Natural frequencies in Hz at angular speed `omega` (rad/s): flap1, flap2, lag1, torsion1.
pub fn mode_frequencies(sp: &Spanwise, mat: &Material, omega: f64) -> [f64; 4] {
    let (kf, mf) = bending_matrices(sp, mat, omega, Bend::Flap, true);
    let ef = gen_eigenvalues(&kf, &mf);
    let (kl, ml) = bending_matrices(sp, mat, omega, Bend::Lag, true);
    let el = gen_eigenvalues(&kl, &ml);
    let (kt, mt) = torsion_matrices(sp, mat);
    let et = gen_eigenvalues(&kt, &mt);
    [hz(ef[0]), hz(ef[1]), hz(el[0]), hz(et[0])]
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

/// Combined normal stress in Pa at the root face of every station.
pub fn stress_profile(sp: &Spanwise, loads: &[StationLoad], mat: &Material, omega: f64) -> Vec<f64> {
    let n = sp.r.len().min(loads.len());
    (0..n)
        .map(|i| {
            let b = sp.r[i] - 0.5 * sp.dr[i];
            let s = sp.sec_at(b);
            let nf = sp.tension(mat, omega, b);
            let (mut mf, mut ml) = (0.0, 0.0);
            for j in i..n {
                let arm = sp.r[j] - b;
                mf += loads[j].dt * sp.dr[j] * arm;
                ml += loads[j].dq / loads[j].r.max(1e-9) * sp.dr[j] * arm;
            }
            nf / s.a + mf.abs() * s.c_flap / s.i_flap + ml.abs() * s.c_lag / s.i_lag
        })
        .collect()
}

/// Static flap deflection of the tip under the thrust loads, with the centrifugal stiffening,
/// in m. The load per element is dt interpolated at the element midpoint.
pub fn tip_deflection(sp: &Spanwise, loads: &[StationLoad], mat: &Material, omega: f64) -> f64 {
    let (k, _) = bending_matrices(sp, mat, omega, Bend::Flap, true);
    let n = k.len();
    let l = (sp.radius - sp.rh) / ELEMENTS as f64;
    let mut f = vec![0.0; n + 2];
    let dt_at = |r: f64| -> f64 {
        let pts: Vec<(f64, f64)> = loads.iter().map(|s| (s.r, s.dt)).collect();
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
    for e in 0..ELEMENTS {
        let q = dt_at(sp.rh + (e as f64 + 0.5) * l);
        let fe = [q * l / 2.0, q * l * l / 12.0, q * l / 2.0, -q * l * l / 12.0];
        for a in 0..4 {
            f[2 * e + a] += fe[a];
        }
    }
    let f: Vec<f64> = f[2..2 + n].to_vec();
    let x = solve_dense(k, f);
    // Free dofs start at node 1: the tip deflection is the second to last entry.
    x[n - 2].abs()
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
    let sigma = stress_profile(&sp, &perf.loads, material, omega).into_iter().fold(0.0, f64::max);
    let max_stress_mpa = sigma / 1e6;
    let safety_factor = if max_stress_mpa > 0.0 { material.yield_mpa / max_stress_mpa } else { f64::INFINITY };
    let tip_deflection_ratio = tip_deflection(&sp, &perf.loads, material, omega) / sp.radius;
    let f = mode_frequencies(&sp, material, omega);
    let margin = campbell_margin(&f, perf.rpm);
    let k = flutter_k(&sp, &perf.loads, f[3]);
    Ok(StructureReport {
        max_stress_mpa,
        safety_factor,
        tip_deflection_ratio,
        modes_hz: MODE_NAMES.iter().zip(f).map(|(n, v)| (n.to_string(), v)).collect(),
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

    /// A rectangle b wide (tangential) and h thick (z), as a polygon.
    fn rect(b: f64, h: f64) -> Section {
        polygon_section(&[(0.0, 0.0), (b, 0.0), (b, h), (0.0, h)]).unwrap()
    }

    fn prism() -> (Spanwise, Material) {
        (Spanwise::prismatic(0.01, 0.1, rect(8e-3, 1.5e-3), 8e-3, 40), PC)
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
        let loads: Vec<StationLoad> = sp
            .r
            .iter()
            .map(|&r| StationLoad { r, dt: 0.0, dq: 0.0, w: 0.0, phi: 0.0, alpha: 0.0, re: 0.0, cl: 0.0, cd: 0.0, dstar_top: 0.0, dstar_bot: 0.0, extrapolated: false })
            .collect();
        let prof = stress_profile(&sp, &loads, &mat, omega);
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
