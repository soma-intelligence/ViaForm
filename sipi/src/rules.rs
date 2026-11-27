//! High-speed budget checks with DRC-ready output: longest unterminated line for a rise
//! time, via stub resonance against the Nyquist frequency, and intra-pair skew.

use crate::math::C0;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A net to check for the unterminated-length budget.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NetLength {
    pub net: String,
    /// Routed length, m.
    pub length: f64,
    /// Delay per metre, s/m.
    pub delay_per_m: f64,
    /// Driver rise time (10-90 % or 20-80 %, as the budget was set), s.
    pub rise_time: f64,
    /// A terminated net is exempt.
    #[serde(default)]
    pub terminated: bool,
}

/// A via whose unused barrel forms a stub.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ViaStub {
    pub net: String,
    /// Stub length (unused barrel below the exit layer), m.
    pub stub_length: f64,
    /// Effective relative permittivity around the barrel.
    pub er: f64,
    /// Data rate, bit/s (Nyquist is half of it for NRZ).
    pub data_rate: f64,
    #[serde(default)]
    pub reference: Option<String>,
}

/// A differential pair.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PairSkew {
    pub pair: String,
    /// Positive leg length, m.
    pub length_p: f64,
    /// Negative leg length, m.
    pub length_n: f64,
    pub delay_per_m: f64,
    /// Skew budget, s. When absent: `skew_fraction_ui` of the unit interval from `data_rate`.
    #[serde(default)]
    pub max_skew: Option<f64>,
    #[serde(default)]
    pub data_rate: Option<f64>,
}

/// Budget settings.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuleSettings {
    /// A line is short enough to leave unterminated when its one-way delay is at most this
    /// fraction of the rise time.
    #[serde(default = "d_frac")]
    pub unterminated_fraction: f64,
    /// Stub quarter-wave resonance must be at least this many times the Nyquist frequency.
    #[serde(default = "d_stub")]
    pub stub_margin: f64,
    /// Skew budget as a fraction of a UI, when a pair gives a data rate and no `max_skew`.
    #[serde(default = "d_skew")]
    pub skew_fraction_ui: f64,
    /// Values above this share of their limit are reported as warnings.
    #[serde(default = "d_warn")]
    pub warn_at: f64,
}

fn d_frac() -> f64 {
    1.0 / 6.0
}
fn d_stub() -> f64 {
    3.0
}
fn d_skew() -> f64 {
    0.1
}
fn d_warn() -> f64 {
    0.8
}

impl Default for RuleSettings {
    fn default() -> Self {
        RuleSettings { unterminated_fraction: d_frac(), stub_margin: d_stub(), skew_fraction_ui: d_skew(), warn_at: d_warn() }
    }
}

/// Everything to check.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RulesInput {
    #[serde(default)]
    pub nets: Vec<NetLength>,
    #[serde(default)]
    pub vias: Vec<ViaStub>,
    #[serde(default)]
    pub pairs: Vec<PairSkew>,
    #[serde(default)]
    pub settings: RuleSettings,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// One finding, shaped for a DRC list.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Finding {
    /// Rule id: `si.unterminated_length`, `si.via_stub`, `si.pair_skew`.
    pub rule: String,
    pub severity: Severity,
    /// Net or pair name.
    pub object: String,
    pub message: String,
    pub measured: f64,
    pub limit: f64,
    /// Unit of `measured` and `limit`: `mm` or `ps`.
    pub unit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RulesReport {
    pub checks: usize,
    pub errors: usize,
    pub warnings: usize,
    pub findings: Vec<Finding>,
}

/// Longest unterminated length for a rise time: `fraction * rise / delay_per_m`, m.
pub fn max_unterminated_length(rise: f64, delay_per_m: f64, fraction: f64) -> f64 {
    fraction * rise / delay_per_m
}

/// Quarter-wave resonance of a via stub, `c / (4 L sqrt(er))`, Hz.
pub fn stub_resonance(stub_length: f64, er: f64) -> f64 {
    C0 / (4.0 * stub_length * er.sqrt())
}

/// Longest stub whose resonance stays `margin` times above the NRZ Nyquist frequency, m.
pub fn max_stub_length(data_rate: f64, er: f64, margin: f64) -> f64 {
    C0 / (4.0 * er.sqrt() * margin * data_rate / 2.0)
}

fn grade(measured: f64, limit: f64, warn_at: f64) -> Option<Severity> {
    if measured > limit {
        Some(Severity::Error)
    } else if measured > warn_at * limit {
        Some(Severity::Warning)
    } else {
        None
    }
}

/// Runs every check.
pub fn check(input: &RulesInput) -> Result<RulesReport, String> {
    let s = &input.settings;
    let mut findings = Vec::new();
    let mut checks = 0;
    for n in &input.nets {
        if !(n.delay_per_m > 0.0 && n.rise_time > 0.0 && n.length >= 0.0) {
            return Err(format!("net `{}` needs positive delay_per_m and rise_time", n.net));
        }
        if n.terminated {
            continue;
        }
        checks += 1;
        let lim = max_unterminated_length(n.rise_time, n.delay_per_m, s.unterminated_fraction);
        if let Some(sev) = grade(n.length, lim, s.warn_at) {
            findings.push(Finding {
                rule: "si.unterminated_length".into(),
                severity: sev,
                object: n.net.clone(),
                message: format!(
                    "{} is {:.1} mm long unterminated; a {:.0} ps edge allows {:.1} mm (delay under {:.2} of the rise time). Terminate it or shorten it.",
                    n.net,
                    n.length * 1e3,
                    n.rise_time * 1e12,
                    lim * 1e3,
                    s.unterminated_fraction
                ),
                measured: n.length * 1e3,
                limit: lim * 1e3,
                unit: "mm".into(),
            });
        }
    }
    for v in &input.vias {
        if !(v.er > 0.0 && v.data_rate > 0.0 && v.stub_length >= 0.0) {
            return Err(format!("via on `{}` needs er > 0 and data_rate > 0", v.net));
        }
        checks += 1;
        let lim = max_stub_length(v.data_rate, v.er, s.stub_margin);
        if let Some(sev) = grade(v.stub_length, lim, s.warn_at) {
            let at = v.reference.as_deref().map(|r| format!(" at {r}")).unwrap_or_default();
            findings.push(Finding {
                rule: "si.via_stub".into(),
                severity: sev,
                object: v.net.clone(),
                message: format!(
                    "Via stub{at} on {} is {:.2} mm and resonates at {:.1} GHz; {:.1} Gb/s needs it under {:.2} mm ({}x Nyquist). Back-drill or change layers.",
                    v.net,
                    v.stub_length * 1e3,
                    stub_resonance(v.stub_length, v.er) / 1e9,
                    v.data_rate / 1e9,
                    lim * 1e3,
                    s.stub_margin
                ),
                measured: v.stub_length * 1e3,
                limit: lim * 1e3,
                unit: "mm".into(),
            });
        }
    }
    for p in &input.pairs {
        let lim = match (p.max_skew, p.data_rate) {
            (Some(m), _) => m,
            (None, Some(r)) if r > 0.0 => s.skew_fraction_ui / r,
            _ => return Err(format!("pair `{}` needs max_skew or data_rate", p.pair)),
        };
        if p.delay_per_m <= 0.0 {
            return Err(format!("pair `{}` needs a positive delay_per_m", p.pair));
        }
        checks += 1;
        let skew = (p.length_p - p.length_n).abs() * p.delay_per_m;
        if let Some(sev) = grade(skew, lim, s.warn_at) {
            let longer = if p.length_p > p.length_n { "P" } else { "N" };
            findings.push(Finding {
                rule: "si.pair_skew".into(),
                severity: sev,
                object: p.pair.clone(),
                message: format!(
                    "{} skew is {:.1} ps ({:.2} mm, {longer} leg longer); budget {:.1} ps. Add length to the shorter leg.",
                    p.pair,
                    skew * 1e12,
                    (p.length_p - p.length_n).abs() * 1e3,
                    lim * 1e12
                ),
                measured: skew * 1e12,
                limit: lim * 1e12,
                unit: "ps".into(),
            });
        }
    }
    let errors = findings.iter().filter(|f| f.severity == Severity::Error).count();
    Ok(RulesReport { checks, errors, warnings: findings.len() - errors, findings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets() {
        // 600 ps edge, 6 ns/m: 100 ps / 6 ns/m = 16.7 mm.
        assert!((max_unterminated_length(600e-12, 6e-9, 1.0 / 6.0) - 0.016_666_666).abs() < 1e-8);
        // 1 mm stub in er 4: c / (4e-3 * 2) = 37.5 GHz.
        assert!((stub_resonance(1e-3, 4.0) - C0 / 8e-3).abs() < 1.0);
        let r = check(&RulesInput {
            nets: vec![NetLength { net: "CLK".into(), length: 0.05, delay_per_m: 6e-9, rise_time: 600e-12, terminated: false }],
            vias: vec![ViaStub { net: "TX0".into(), stub_length: 1.5e-3, er: 4.0, data_rate: 25e9, reference: None }],
            pairs: vec![PairSkew { pair: "USB".into(), length_p: 0.1, length_n: 0.1005, delay_per_m: 6e-9, max_skew: Some(5e-12), data_rate: None }],
            settings: RuleSettings::default(),
        })
        .unwrap();
        assert_eq!(r.checks, 3);
        assert_eq!(r.errors, 2); // CLK and the stub are too long; 3 ps of skew is under 80 % of 5 ps
        assert_eq!(r.warnings, 0);
    }
}
