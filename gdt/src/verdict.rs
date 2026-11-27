//! Three-state verdict after ISO 14253-1, compatible with `viaform-inspect`.
//!
//! A geometric tolerance has one specification limit, the upper one (the zone width); zero is a
//! natural bound, not a specification limit. The guard band rule (k = 2 by default) says
//! conforming when `value + U <= limit`, nonconforming when `value - U > limit`, indeterminate in
//! between. [`InspectCharacteristic`] carries the same fields as a `viaform.measure/1`
//! characteristic; its lower limit is set to `-upper` so the measure crate's two-sided judge
//! reproduces this one-sided verdict exactly.

use serde::{Deserialize, Serialize};

/// Same spelling as `viaform_measure::Verdict`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Conforming,
    Indeterminate,
    Nonconforming,
}

/// Same spelling as `viaform_measure::DecisionRule`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionRule {
    Simple,
    #[default]
    Iso14253Guard,
}

/// Judge `value` against an upper limit with standard uncertainty `u` and coverage factor `k`.
pub fn judge_upper(value: f64, upper: f64, u: f64, k: f64, rule: DecisionRule) -> Verdict {
    match rule {
        DecisionRule::Simple => {
            if value <= upper {
                Verdict::Conforming
            } else {
                Verdict::Nonconforming
            }
        }
        DecisionRule::Iso14253Guard => {
            let big_u = k * u;
            if value + big_u <= upper {
                Verdict::Conforming
            } else if value - big_u > upper {
                Verdict::Nonconforming
            } else {
                Verdict::Indeterminate
            }
        }
    }
}

/// `viaform.measure/1` uncertainty (type B, given by the caller).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectUncertainty {
    pub standard: f64,
    pub k: f64,
    pub evaluation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectMeasured {
    pub value: f64,
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty: Option<InspectUncertainty>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectAnchor {
    #[serde(rename = "type")]
    pub kind: String,
    pub body: String,
    pub persistent_name: String,
}

/// A characteristic shaped like `viaform_measure::Characteristic` (it deserialises into it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectCharacteristic {
    pub id: String,
    /// `flatness`, `cylindricity`, `position`, `profile`...
    pub kind: String,
    pub target: InspectAnchor,
    pub nominal: f64,
    pub lower: f64,
    pub upper: f64,
    pub measured: InspectMeasured,
    pub instrument: String,
    pub verdict: Verdict,
}
