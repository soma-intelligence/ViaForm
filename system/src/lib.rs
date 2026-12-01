//! `viaform-system`: the system level above one board.
//!
//! | Module | Does |
//! |---|---|
//! | [`multiboard`] | several boards, connectors and cables (ribbons, harnesses, board to board); system netlist, checks, netlist and wire list export |
//! | [`flex`] | rigid-flex: stackup per zone, IPC-2223 bend radius, bend area rules, folding into a 3D pose per rigid zone |
//! | [`variant`] | assembly variants: fitted, not fitted, replaced parts; BOM and placement per variant, power check |
//! | [`commands`] | the `system.*`, `flex.*` and `variant.*` commands, JSON in and out, each with a JSON Schema |
//! | [`demo`] | the demo projects the CLI and the tests use |
//!
//! Units follow `viaform-pcb` at the JSON boundary: millimetres, degrees, KiCad layer names
//! (`F.Cu`, `In1.Cu`.., `B.Cu`). Stackups are `viaform-ecadpro` stackups. Poses are 3 rows of
//! 4 (rotation then translation, millimetres), the layout `occurrence.move` takes.
//! Clean-room: written from public standards summaries and textbook geometry, no EDA source read.

#![forbid(unsafe_code)]

pub mod commands;
pub mod demo;
pub mod flex;
pub mod geom;
pub mod multiboard;
pub mod variant;

use serde::{Deserialize, Serialize};

/// A finding of any check. `error` findings block manufacturing, `warning` ones want a look.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Issue {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    /// What the finding is about (board, connector, pin, link, net, zone, bend, refdes...).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub at: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

impl Issue {
    pub fn new(severity: Severity, code: &str, message: impl Into<String>) -> Self {
        Issue { severity, code: code.into(), message: message.into(), at: Default::default() }
    }
    pub fn error(code: &str, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }
    pub fn warning(code: &str, message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, message)
    }
    /// Adds a location key.
    pub fn at(mut self, key: &str, value: impl Into<String>) -> Self {
        self.at.insert(key.into(), value.into());
        self
    }
}

/// Codes of the issues in `issues`, in order (handy in tests).
pub fn codes(issues: &[Issue]) -> Vec<&str> {
    issues.iter().map(|i| i.code.as_str()).collect()
}

/// RFC 4180 field: quoted when it holds a comma, a quote or a line break.
pub(crate) fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Shortest decimal for a number in text exports.
pub(crate) fn fmt_num(x: f64) -> String {
    let y = geom::tidy(x);
    if y.fract() == 0.0 && y.abs() < 1e15 { format!("{}", y as i64) } else { format!("{y}") }
}
