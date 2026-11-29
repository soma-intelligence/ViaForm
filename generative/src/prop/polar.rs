//! Airfoil polar lookup for blade element momentum.
//!
//! The table comes from NeuralFoil (`docs/generative/prop5/polars.json`): per airfoil, lift, drag
//! and moment coefficients, the displacement thickness at the trailing edge (delta*/chord) on
//! both surfaces and a model confidence, on a grid of 12 Reynolds numbers (log spaced) by 61
//! angles of attack (-10 to 20 degrees). The table stores degrees; every angle given to or
//! returned from this module is in radians (SI rule of `prop`).
//!
//! Lookup rules:
//! - Inside the table: bilinear in (ln Re, alpha).
//! - Reynolds number outside the grid clamps to the nearest row and sets `extrapolated`.
//! - Angle outside the table: Viterna and Corrigan post-stall model (below), joined
//!   continuously at the table's alpha limits, valid over -180 to 180 degrees, `extrapolated`.
//! - `extrapolated` is also set where the interpolated model confidence is below 0.8.

use std::path::Path;

use serde::Deserialize;

/// Flat plate maximum drag coefficient, aspect ratio over 50 (Viterna and Corrigan 1982, as
/// tabulated in Hansen, Aerodynamics of Wind Turbines, table of CD,max versus aspect ratio).
const CD_MAX: f64 = 1.98;
/// Below this interpolated confidence a lookup counts as extrapolated.
const CONFIDENCE_FLOOR: f64 = 0.8;
/// Slack when deciding whether an angle is inside the table, in degrees (rounding of
/// radian to degree conversions).
const EDGE_TOL_DEG: f64 = 1e-9;

/// Coefficients at one operating point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coeffs {
    /// Lift coefficient.
    pub cl: f64,
    /// Drag coefficient.
    pub cd: f64,
    /// Pitching moment coefficient about the quarter chord.
    pub cm: f64,
    /// Displacement thickness over chord at the trailing edge, upper surface.
    pub dstar_top: f64,
    /// Displacement thickness over chord at the trailing edge, lower surface.
    pub dstar_bot: f64,
    /// True when Re was clamped, alpha is outside the table, or the model confidence is low.
    pub extrapolated: bool,
}

/// One table cell (one airfoil, one Re, one alpha). The angle is in the grid, not here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub cl: f64,
    pub cd: f64,
    pub cm: f64,
    pub dstar_top: f64,
    pub dstar_bot: f64,
    /// Model confidence, 0 to 1.
    pub confidence: f64,
}

/// A set of airfoil polars on a shared (Re, alpha) grid.
#[derive(Clone, Debug)]
pub struct PolarSet {
    names: Vec<String>,
    re: Vec<f64>,
    ln_re: Vec<f64>,
    alpha_deg: Vec<f64>,
    /// Per airfoil, row major `[re][alpha]`.
    tables: Vec<Vec<Node>>,
}

#[derive(Deserialize)]
struct FileAirfoil {
    name: String,
    cl: Vec<Vec<Option<f64>>>,
    cd: Vec<Vec<Option<f64>>>,
    cm: Vec<Vec<Option<f64>>>,
    dstar_top: Vec<Vec<Option<f64>>>,
    dstar_bot: Vec<Vec<Option<f64>>>,
    confidence: Vec<Vec<Option<f64>>>,
}

#[derive(Deserialize)]
struct File {
    re: Vec<f64>,
    alpha_deg: Vec<f64>,
    airfoils: Vec<FileAirfoil>,
}

fn flatten(name: &str, field: &str, m: &[Vec<Option<f64>>], nr: usize, na: usize) -> Result<Vec<f64>, String> {
    if m.len() != nr {
        return Err(format!("polars: airfoil {name}, {field}: ragged array, {} rows for {nr} Re values", m.len()));
    }
    let mut out = Vec::with_capacity(nr * na);
    for (i, row) in m.iter().enumerate() {
        if row.len() != na {
            return Err(format!("polars: airfoil {name}, {field}: ragged array, row {i} has {} values for {na} angles", row.len()));
        }
        for (j, v) in row.iter().enumerate() {
            match v {
                Some(x) if x.is_finite() => out.push(*x),
                _ => return Err(format!("polars: airfoil {name}, {field}: NaN or missing value at row {i}, column {j}")),
            }
        }
    }
    Ok(out)
}

impl PolarSet {
    /// Reads `polars.json`. Errors name the file and the problem: missing file, bad JSON,
    /// ragged arrays, NaN or null values, bad grids.
    pub fn load(path: &Path) -> Result<PolarSet, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("polars: cannot read {}: {e}", path.display()))?;
        let f: File = serde_json::from_str(&text).map_err(|e| format!("polars: {} is not valid polar JSON: {e}", path.display()))?;
        let (nr, na) = (f.re.len(), f.alpha_deg.len());
        let mut names = Vec::new();
        let mut tables = Vec::new();
        for a in &f.airfoils {
            let n = a.name.as_str();
            let cl = flatten(n, "cl", &a.cl, nr, na)?;
            let cd = flatten(n, "cd", &a.cd, nr, na)?;
            let cm = flatten(n, "cm", &a.cm, nr, na)?;
            let dt = flatten(n, "dstar_top", &a.dstar_top, nr, na)?;
            let db = flatten(n, "dstar_bot", &a.dstar_bot, nr, na)?;
            let cf = flatten(n, "confidence", &a.confidence, nr, na)?;
            names.push(a.name.clone());
            tables.push(
                (0..nr * na)
                    .map(|k| Node { cl: cl[k], cd: cd[k], cm: cm[k], dstar_top: dt[k], dstar_bot: db[k], confidence: cf[k] })
                    .collect(),
            );
        }
        PolarSet::from_tables(names, f.re, f.alpha_deg, tables).map_err(|e| format!("{e} ({})", path.display()))
    }

    /// In-memory constructor. `alpha_deg` is in degrees like the file; each table is row major
    /// `[re][alpha]` (`tables[k][i * alpha_deg.len() + j]`). Grids must be strictly increasing
    /// with at least two entries, Re positive, every value finite.
    pub fn from_tables(names: Vec<String>, re: Vec<f64>, alpha_deg: Vec<f64>, tables: Vec<Vec<Node>>) -> Result<PolarSet, String> {
        let up = |v: &[f64]| v.len() >= 2 && v.iter().all(|x| x.is_finite()) && v.windows(2).all(|w| w[1] > w[0]);
        if !up(&re) || re[0] <= 0.0 {
            return Err("polars: Re grid must be positive, finite and strictly increasing (two or more values)".into());
        }
        if !up(&alpha_deg) {
            return Err("polars: alpha grid must be finite and strictly increasing (two or more values)".into());
        }
        if names.len() != tables.len() || names.is_empty() {
            return Err("polars: need at least one airfoil, one table per name".into());
        }
        for (n, t) in names.iter().zip(&tables) {
            if t.len() != re.len() * alpha_deg.len() {
                return Err(format!("polars: airfoil {n}: table has {} cells, grid has {}", t.len(), re.len() * alpha_deg.len()));
            }
            let finite = |c: &Node| [c.cl, c.cd, c.cm, c.dstar_top, c.dstar_bot, c.confidence].iter().all(|v| v.is_finite());
            if !t.iter().all(finite) {
                return Err(format!("polars: airfoil {n}: NaN or infinite value in table"));
            }
        }
        let ln_re = re.iter().map(|r| r.ln()).collect();
        Ok(PolarSet { names, re, ln_re, alpha_deg, tables })
    }

    /// Test and analysis constructor: samples `f(airfoil, re, alpha_rad)` on the given grids
    /// (`alpha_rad` in radians, strictly increasing). Confidence is 1 everywhere. Use it for a
    /// synthetic polar such as a flat plate with `cd = 0`. Panics if the grids are invalid
    /// (fewer than two points, not increasing, Re not positive).
    pub fn from_fn(names: Vec<String>, re_grid: &[f64], alpha_grid_rad: &[f64], f: impl Fn(usize, f64, f64) -> Coeffs) -> PolarSet {
        let mut tables = Vec::new();
        for k in 0..names.len() {
            let mut t = Vec::with_capacity(re_grid.len() * alpha_grid_rad.len());
            for &r in re_grid {
                for &a in alpha_grid_rad {
                    let c = f(k, r, a);
                    t.push(Node { cl: c.cl, cd: c.cd, cm: c.cm, dstar_top: c.dstar_top, dstar_bot: c.dstar_bot, confidence: 1.0 });
                }
            }
            tables.push(t);
        }
        let alpha_deg = alpha_grid_rad.iter().map(|a| a.to_degrees()).collect();
        PolarSet::from_tables(names, re_grid.to_vec(), alpha_deg, tables).expect("PolarSet::from_fn: invalid grid")
    }

    /// Airfoil names, in index order.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The Reynolds number grid.
    pub fn re_grid(&self) -> &[f64] {
        &self.re
    }

    /// The angle grid in degrees.
    pub fn alpha_grid_deg(&self) -> &[f64] {
        &self.alpha_deg
    }

    /// The raw table cell of airfoil `k` at Re index `i` and alpha index `j`.
    pub fn table_node(&self, k: usize, i: usize, j: usize) -> Node {
        self.tables[k][i * self.alpha_deg.len() + j]
    }

    /// Coefficients of airfoil `airfoil` at Reynolds number `re` and angle of attack `alpha`
    /// (radians). Never NaN for finite input; a non-positive or tiny Re clamps to the lowest row.
    pub fn eval(&self, airfoil: usize, re: f64, alpha: f64) -> Coeffs {
        let (lo, hi) = (self.re[0], self.re[self.re.len() - 1]);
        let re_c = if re.is_finite() { re.clamp(lo, hi) } else { lo };
        let mut extrapolated = re_c != re;
        let amin = self.alpha_deg[0];
        let amax = self.alpha_deg[self.alpha_deg.len() - 1];
        let a_deg = alpha.to_degrees();
        let n = if a_deg >= amin - EDGE_TOL_DEG && a_deg <= amax + EDGE_TOL_DEG {
            self.interp(airfoil, re_c, a_deg.clamp(amin, amax))
        } else {
            extrapolated = true;
            return self.post_stall(airfoil, re_c, alpha, extrapolated);
        };
        extrapolated |= n.confidence < CONFIDENCE_FLOOR;
        Coeffs { cl: n.cl, cd: n.cd, cm: n.cm, dstar_top: n.dstar_top, dstar_bot: n.dstar_bot, extrapolated }
    }

    /// Mix of two airfoils: `(1 - w) * a + w * b` on every coefficient; `extrapolated` if either is.
    pub fn eval_blend(&self, a: usize, b: usize, w: f64, re: f64, alpha: f64) -> Coeffs {
        let (p, q) = (self.eval(a, re, alpha), self.eval(b, re, alpha));
        let m = |x: f64, y: f64| (1.0 - w) * x + w * y;
        Coeffs {
            cl: m(p.cl, q.cl),
            cd: m(p.cd, q.cd),
            cm: m(p.cm, q.cm),
            dstar_top: m(p.dstar_top, q.dstar_top),
            dstar_bot: m(p.dstar_bot, q.dstar_bot),
            extrapolated: p.extrapolated || q.extrapolated,
        }
    }

    /// Bilinear lookup in (ln Re, alpha degrees); both already inside the grid.
    fn interp(&self, k: usize, re: f64, a_deg: f64) -> Node {
        let (i, tr) = cell(&self.ln_re, re.ln());
        let (j, ta) = cell(&self.alpha_deg, a_deg);
        let na = self.alpha_deg.len();
        let t = &self.tables[k];
        let (n00, n01, n10, n11) = (t[i * na + j], t[i * na + j + 1], t[(i + 1) * na + j], t[(i + 1) * na + j + 1]);
        let mix = |f: fn(&Node) -> f64| {
            let lo = f(&n00) * (1.0 - ta) + f(&n01) * ta;
            let hi = f(&n10) * (1.0 - ta) + f(&n11) * ta;
            lo * (1.0 - tr) + hi * tr
        };
        Node {
            cl: mix(|n| n.cl),
            cd: mix(|n| n.cd),
            cm: mix(|n| n.cm),
            dstar_top: mix(|n| n.dstar_top),
            dstar_bot: mix(|n| n.dstar_bot),
            confidence: mix(|n| n.confidence),
        }
    }

    /// Viterna and Corrigan post-stall coefficients (Viterna and Corrigan, NASA CP-2230, 1982):
    /// with the stall point (alpha_s, CL_s, CD_s) and CD_max,
    ///   CL = A1 sin 2a + A2 cos^2 a / sin a,   A1 = CD_max / 2,
    ///        A2 = (CL_s - CD_max sin a_s cos a_s) sin a_s / cos^2 a_s
    ///   CD = B1 sin^2 a + B2 cos a,            B1 = CD_max,
    ///        B2 = (CD_s - CD_max sin^2 a_s) / cos a_s
    /// The stall point is the table's alpha limit on the side of the angle, at the clamped Re, so
    /// the curve meets the table without a jump. The negative side is the mirror image (CL sign
    /// flipped) with the table's lower limit as stall point. From 90 degrees on (flow from the
    /// trailing edge) the model is the pure flat plate, CL = CD_max/2 sin 2a, CD = CD_max sin^2 a,
    /// which equals the model at 90 degrees. The formula is not used below the stall angle, so
    /// the 1 / sin a term never reaches zero. cm and the displacement thicknesses hold their
    /// value at the table edge (a flat plate estimate of cm would need the centre of pressure
    /// and is not worth the extra assumption for a blade element sum).
    fn post_stall(&self, k: usize, re: f64, alpha: f64, extrapolated: bool) -> Coeffs {
        let amin = self.alpha_deg[0];
        let amax = self.alpha_deg[self.alpha_deg.len() - 1];
        // Wrap to (-pi, pi].
        let two_pi = std::f64::consts::TAU;
        let mut a = alpha % two_pi;
        if a > std::f64::consts::PI {
            a -= two_pi;
        } else if a <= -std::f64::consts::PI {
            a += two_pi;
        }
        let sign = if a >= 0.0 { 1.0 } else { -1.0 };
        let b = a.abs();
        let edge = self.interp(k, re, if sign > 0.0 { amax } else { amin });
        let (cl, cd) = if b >= std::f64::consts::FRAC_PI_2 {
            (sign * CD_MAX / 2.0 * (2.0 * b).sin(), CD_MAX * b.sin().powi(2))
        } else {
            let as_ = (if sign > 0.0 { amax } else { -amin }).to_radians();
            let cls = sign * edge.cl;
            let (sa, ca) = (as_.sin(), as_.cos());
            let a2 = (cls - CD_MAX * sa * ca) * sa / (ca * ca);
            let b2 = (edge.cd - CD_MAX * sa * sa) / ca;
            (
                sign * (CD_MAX / 2.0 * (2.0 * b).sin() + a2 * b.cos().powi(2) / b.sin()),
                CD_MAX * b.sin().powi(2) + b2 * b.cos(),
            )
        };
        Coeffs { cl, cd: cd.max(0.0), cm: edge.cm, dstar_top: edge.dstar_top, dstar_bot: edge.dstar_bot, extrapolated }
    }
}

/// Cell index `i` (0..n-2) and fraction `t` in [0, 1] of `x` on the increasing grid `g`.
fn cell(g: &[f64], x: f64) -> (usize, f64) {
    let n = g.len();
    let i = g.partition_point(|v| *v <= x).saturating_sub(1).min(n - 2);
    (i, ((x - g[i]) / (g[i + 1] - g[i])).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn set() -> PolarSet {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5/polars.json");
        PolarSet::load(&p).expect("polars.json loads")
    }

    #[test]
    fn lookup_hits_grid_node() {
        let s = set();
        let t = s.table_node(0, 3, 20);
        let c = s.eval(0, s.re_grid()[3], s.alpha_grid_deg()[20].to_radians());
        assert!((c.cl - t.cl).abs() < 1e-12 && (c.cd - t.cd).abs() < 1e-12 && (c.cm - t.cm).abs() < 1e-12);
        assert!((c.dstar_top - t.dstar_top).abs() < 1e-12 && (c.dstar_bot - t.dstar_bot).abs() < 1e-12);
    }

    #[test]
    fn between_nodes_is_bilinear_in_log_re() {
        let s = set();
        let (r0, r1) = (s.re_grid()[4], s.re_grid()[5]);
        let re = (r0 * r1).sqrt(); // halfway in log Re
        let a = 5.0f64.to_radians();
        let j = s.alpha_grid_deg().iter().position(|x| (*x - 5.0).abs() < 1e-9).unwrap();
        let (n0, n1) = (s.table_node(1, 4, j), s.table_node(1, 5, j));
        let c = s.eval(1, re, a);
        assert!((c.cl - 0.5 * (n0.cl + n1.cl)).abs() < 1e-9);
        assert!((c.cd - 0.5 * (n0.cd + n1.cd)).abs() < 1e-9);
    }

    #[test]
    fn post_stall_is_flat_plate() {
        let s = set();
        let a = 60.0f64.to_radians();
        let c = s.eval(6, 1e5, a);
        let flat = 1.98 / 2.0 * (2.0 * a).sin();
        assert!((c.cl - flat).abs() < 0.15, "cl {} flat {}", c.cl, flat);
        assert!(c.extrapolated);
    }

    #[test]
    fn low_re_clamps_without_nan() {
        let s = set();
        for k in 0..s.names().len() {
            let mut d = -40.0;
            while d <= 90.0 {
                let c = s.eval(k, 2e3, f64::to_radians(d));
                for v in [c.cl, c.cd, c.cm, c.dstar_top, c.dstar_bot] {
                    assert!(v.is_finite(), "airfoil {k} alpha {d}");
                }
                assert!(c.extrapolated);
                d += 1.0;
            }
        }
    }

    #[test]
    fn blend_is_linear_in_w() {
        let s = set();
        let (re, a) = (8e4, 4.0f64.to_radians());
        let (c0, c1) = (s.eval(0, re, a), s.eval(2, re, a));
        let c = s.eval_blend(0, 2, 0.3, re, a);
        assert!((c.cl - (0.7 * c0.cl + 0.3 * c1.cl)).abs() < 1e-12);
        assert!((c.cd - (0.7 * c0.cd + 0.3 * c1.cd)).abs() < 1e-12);
        assert_eq!(s.eval_blend(0, 2, 0.0, re, a).cl, c0.cl);
        assert_eq!(s.eval_blend(0, 2, 1.0, re, a).cl, c1.cl);
    }

    #[test]
    fn post_stall_is_continuous_and_finite_everywhere() {
        let s = set();
        for k in 0..s.names().len() {
            for (edge, eps) in [(20.0f64, 1e-6), (-10.0, 1e-6)] {
                let inside = s.eval(k, 5e4, (edge - edge.signum() * eps).to_radians());
                let outside = s.eval(k, 5e4, (edge + edge.signum() * eps).to_radians());
                assert!((inside.cl - outside.cl).abs() < 1e-4, "cl jump at {edge}");
                assert!((inside.cd - outside.cd).abs() < 1e-4, "cd jump at {edge}");
            }
            let mut d = -180.0;
            while d <= 180.0 {
                let c = s.eval(k, 1e5, f64::to_radians(d));
                assert!(c.cl.is_finite() && c.cd.is_finite() && c.cd >= 0.0, "alpha {d}");
                d += 0.5;
            }
        }
    }

    #[test]
    fn low_confidence_marks_extrapolated() {
        let names = vec!["x".to_string()];
        let s = PolarSet::from_tables(
            names,
            vec![1e4, 1e5],
            vec![-10.0, 0.0, 20.0],
            vec![vec![Node { cl: 0.1, cd: 0.01, cm: 0.0, dstar_top: 0.01, dstar_bot: 0.01, confidence: 0.5 }; 6]],
        )
        .unwrap();
        assert!(s.eval(0, 5e4, 0.0).extrapolated);
    }

    #[test]
    fn from_fn_builds_flat_plate() {
        let s = PolarSet::from_fn(
            vec!["plate".into()],
            &[1e4, 1e6],
            &[-0.2, 0.0, 0.4],
            |_, _, a| Coeffs { cl: 2.0 * std::f64::consts::PI * a, cd: 0.0, cm: 0.0, dstar_top: 0.0, dstar_bot: 0.0, extrapolated: false },
        );
        let c = s.eval(0, 1e5, 0.1);
        assert!((c.cl - 2.0 * std::f64::consts::PI * 0.1).abs() < 1e-9);
        assert_eq!(c.cd, 0.0);
        assert!(!c.extrapolated);
    }

    #[test]
    fn load_errors_are_clear() {
        let e = PolarSet::load(std::path::Path::new("/nonexistent/polars.json")).unwrap_err();
        assert!(e.contains("polars.json"), "{e}");
        let dir = std::env::temp_dir().join("prop5_polar_test");
        std::fs::create_dir_all(&dir).unwrap();
        let ragged = dir.join("ragged.json");
        std::fs::write(&ragged, r#"{"re":[1e4,1e5],"alpha_deg":[0,1],"airfoils":[{"name":"a","tc":0.1,"cl":[[0,0],[0]],"cd":[[0,0],[0,0]],"cm":[[0,0],[0,0]],"dstar_top":[[0,0],[0,0]],"dstar_bot":[[0,0],[0,0]],"xtr_top":[[0,0],[0,0]],"confidence":[[1,1],[1,1]]}]}"#).unwrap();
        let e = PolarSet::load(&ragged).unwrap_err();
        assert!(e.contains("ragged") || e.contains("shape"), "{e}");
        let nan = dir.join("nan.json");
        std::fs::write(&nan, r#"{"re":[1e4,1e5],"alpha_deg":[0,1],"airfoils":[{"name":"a","tc":0.1,"cl":[[0,null],[0,0]],"cd":[[0,0],[0,0]],"cm":[[0,0],[0,0]],"dstar_top":[[0,0],[0,0]],"dstar_bot":[[0,0],[0,0]],"xtr_top":[[0,0],[0,0]],"confidence":[[1,1],[1,1]]}]}"#).unwrap();
        assert!(PolarSet::load(&nan).is_err());
    }
}
