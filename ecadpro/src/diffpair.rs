//! Differential pairs: rules and the check of a routed pair (gap, coupling, skew, phase).

use crate::geom::{P, at_arc, length, point_polyline};
use crate::impedance::{self, LineKind, Method, solver};
use crate::stackup::Stackup;
use serde::{Deserialize, Serialize};

fn default_z_tol() -> f64 {
    10.0
}

/// Rules of one pair class. Lengths in mm.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Differential impedance target (ohm), checked when a stackup and layer are given.
    #[serde(default)]
    pub z_diff: Option<f64>,
    /// Allowed impedance deviation, percent.
    #[serde(default = "default_z_tol")]
    pub z_tolerance_pct: f64,
    /// Edge-to-edge gap of the coupled sections.
    pub gap: f64,
    /// Allowed gap deviation; default 10 % of the gap.
    #[serde(default)]
    pub gap_tolerance: Option<f64>,
    /// Longest total length allowed outside the coupled gap (fan-out, pads, obstacles).
    pub max_uncoupled: f64,
    /// Largest length difference between the two lines.
    pub max_skew: f64,
    /// Largest running length difference along the route (phase); none = not checked.
    #[serde(default)]
    pub max_phase_skew: Option<f64>,
}

impl Rule {
    pub fn gap_tol(&self) -> f64 {
        self.gap_tolerance.unwrap_or(0.1 * self.gap)
    }
}

/// A routed pair: centrelines of the positive and negative lines, from the driver end.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub p: Vec<P>,
    pub n: Vec<P>,
    pub width: f64,
    /// Width of the negative line when it differs (an asymmetry the check reports).
    #[serde(default)]
    pub width_n: Option<f64>,
    #[serde(default)]
    pub layer: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Section {
    pub line: &'static str,
    pub from_mm: f64,
    pub to_mm: f64,
    pub length_mm: f64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Violation {
    pub code: &'static str,
    pub message: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Report {
    pub ok: bool,
    pub length_p: f64,
    pub length_n: f64,
    /// |Lp - Ln| (static skew, the misalignment at the receiver).
    pub skew: f64,
    /// Largest running length difference along the coupled route (dynamic skew).
    pub phase_skew: f64,
    pub gap_min: f64,
    pub gap_max: f64,
    pub gap_mean: f64,
    pub coupled_length: f64,
    pub uncoupled_length: f64,
    pub longest_uncoupled: f64,
    pub uncoupled_sections: Vec<Section>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_diff: Option<f64>,
    pub violations: Vec<Violation>,
    pub warnings: Vec<String>,
}

struct Scan {
    gaps: Vec<f64>,
    coupled: f64,
    uncoupled: Vec<Section>,
    phase: f64,
}

/// Walk `a` in small steps, measuring the gap to `b` and the arc position of the match.
fn scan(name: &'static str, a: &[P], b: &[P], w_sum_half: f64, rule: &Rule) -> Scan {
    let la = length(a);
    let step = (rule.gap.min(w_sum_half) / 4.0)
        .max(la / 20_000.0)
        .max(1e-4);
    let n = (la / step).ceil().max(1.0) as usize;
    let ds = la / n as f64;
    let tol = rule.gap_tol();
    let mut out = Scan {
        gaps: Vec::new(),
        coupled: 0.0,
        uncoupled: Vec::new(),
        phase: 0.0,
    };
    let mut open: Option<f64> = None;
    for k in 0..=n {
        let s = k as f64 * ds;
        let (p, _) = at_arc(a, s);
        let (d, sb) = point_polyline(p, b);
        let gap = d - w_sum_half;
        out.gaps.push(gap);
        let coupled = (gap - rule.gap).abs() <= tol;
        let w = if k == 0 || k == n { 0.5 * ds } else { ds };
        if coupled {
            out.coupled += w;
            out.phase = out.phase.max((s - sb).abs());
            if let Some(f) = open.take() {
                out.uncoupled.push(Section {
                    line: name,
                    from_mm: f,
                    to_mm: s,
                    length_mm: s - f,
                });
            }
        } else if open.is_none() {
            open = Some(s);
        }
    }
    if let Some(f) = open {
        out.uncoupled.push(Section {
            line: name,
            from_mm: f,
            to_mm: la,
            length_mm: la - f,
        });
    }
    out
}

/// Check a routed pair against a rule. With a stackup and the route's layer, the
/// differential impedance at the rule's gap is computed and compared with the target.
pub fn check(
    route: &Route,
    rule: &Rule,
    stackup: Option<&Stackup>,
    method: Method,
    f_hz: f64,
) -> Result<Report, String> {
    if route.p.len() < 2 || route.n.len() < 2 {
        return Err("each line needs at least two points".into());
    }
    if !(route.width > 0.0 && rule.gap > 0.0) {
        return Err("width and gap must be > 0".into());
    }
    let wn = route.width_n.unwrap_or(route.width);
    let half = 0.5 * (route.width + wn);
    let sp = scan("p", &route.p, &route.n, half, rule);
    let sn = scan("n", &route.n, &route.p, half, rule);
    let (lp, ln) = (length(&route.p), length(&route.n));
    let gaps: Vec<f64> = sp.gaps.iter().chain(&sn.gaps).copied().collect();
    let coupled: Vec<f64> = gaps
        .iter()
        .copied()
        .filter(|g| (g - rule.gap).abs() <= rule.gap_tol())
        .collect();
    let mean = if coupled.is_empty() {
        f64::NAN
    } else {
        coupled.iter().sum::<f64>() / coupled.len() as f64
    };
    let unc_p: f64 = sp.uncoupled.iter().map(|s| s.length_mm).sum();
    let unc_n: f64 = sn.uncoupled.iter().map(|s| s.length_mm).sum();
    let mut sections = sp.uncoupled;
    sections.extend(sn.uncoupled);
    let longest = sections.iter().map(|s| s.length_mm).fold(0.0, f64::max);
    let mut r = Report {
        ok: true,
        length_p: lp,
        length_n: ln,
        skew: (lp - ln).abs(),
        phase_skew: sp.phase.max(sn.phase),
        gap_min: gaps.iter().copied().fold(f64::INFINITY, f64::min),
        gap_max: gaps.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        gap_mean: mean,
        coupled_length: sp.coupled.min(sn.coupled),
        uncoupled_length: unc_p.max(unc_n),
        longest_uncoupled: longest,
        uncoupled_sections: sections,
        z_diff: None,
        violations: Vec::new(),
        warnings: Vec::new(),
    };
    let mut v = |code, message: String| r.violations.push(Violation { code, message });
    if r.uncoupled_length > rule.max_uncoupled + 1e-9 {
        v(
            "uncoupled",
            format!(
                "{:.3} mm outside the {} mm gap (max {} mm)",
                r.uncoupled_length, rule.gap, rule.max_uncoupled
            ),
        );
    }
    if r.skew > rule.max_skew + 1e-9 {
        v(
            "skew",
            format!(
                "lines differ by {:.3} mm (max {} mm)",
                r.skew, rule.max_skew
            ),
        );
    }
    if let Some(m) = rule.max_phase_skew
        && r.phase_skew > m + 1e-9
    {
        v(
            "phase_skew",
            format!(
                "running length difference reaches {:.3} mm (max {m} mm)",
                r.phase_skew
            ),
        );
    }
    if r.gap_min < rule.gap - rule.gap_tol() - 1e-9 {
        v(
            "gap_low",
            format!(
                "gap narrows to {:.4} mm (rule {} +/- {:.4} mm)",
                r.gap_min,
                rule.gap,
                rule.gap_tol()
            ),
        );
    }
    if (wn - route.width).abs() > 1e-9 {
        v(
            "asymmetric_width",
            format!("line widths differ: {} mm and {} mm", route.width, wn),
        );
    }
    if r.coupled_length <= 0.0 {
        v("not_coupled", "no section runs at the rule gap".into());
    }
    if let Some(target) = rule.z_diff {
        match (stackup, &route.layer) {
            (Some(st), Some(layer)) => {
                let (g, w) = impedance::geometry_on_layer(
                    st,
                    layer,
                    route.width,
                    LineKind::Diff(rule.gap),
                    f_hz,
                )?;
                let a = impedance::analyze(&g, method, f_hz, &solver::Options::default())?;
                let z = a.z_diff.unwrap_or(f64::NAN);
                r.z_diff = Some(z);
                r.warnings.extend(w);
                r.warnings.extend(a.warnings);
                let dev = 100.0 * (z - target) / target;
                if dev.abs() > rule.z_tolerance_pct {
                    r.violations.push(Violation {
                        code: "impedance",
                        message: format!(
                            "Zdiff {z:.1} ohm is {dev:+.1} % from {target} ohm (tolerance {} %)",
                            rule.z_tolerance_pct
                        ),
                    });
                }
            }
            _ => r
                .warnings
                .push("impedance not checked: give a stackup and the route's layer".into()),
        }
    }
    r.ok = r.violations.is_empty();
    Ok(r)
}
