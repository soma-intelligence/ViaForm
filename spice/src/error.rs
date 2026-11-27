//! One error type for the whole simulator: where it happened (file, line, column) when the
//! problem comes from the netlist, and what kind of failure it is.

use std::fmt;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// Netlist syntax: bad token, missing field, unknown card.
    Parse,
    /// Netlist meaning: unknown model, undefined parameter, bad reference.
    Elaborate,
    /// Newton-Raphson did not converge with every fallback.
    Convergence,
    /// The circuit matrix is singular (floating node, loop of voltage sources).
    Singular,
    /// An analysis could not run (time step too small, bad sweep).
    Analysis,
    /// File access (include, output).
    Io,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpiceError {
    pub kind: ErrorKind,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
}

impl SpiceError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        SpiceError { kind, message: message.into(), file: None, line: None, column: None }
    }

    pub fn at(kind: ErrorKind, message: impl Into<String>, loc: &Loc) -> Self {
        SpiceError {
            kind,
            message: message.into(),
            file: loc.file.clone(),
            line: Some(loc.line),
            column: Some(loc.col),
        }
    }
}

impl fmt::Display for SpiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}:")?;
        }
        if let Some(l) = self.line {
            write!(f, "{l}:")?;
            if let Some(c) = self.column {
                write!(f, "{c}:")?;
            }
            f.write_str(" ")?;
        } else if self.file.is_some() {
            f.write_str(" ")?;
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for SpiceError {}

/// A position in a netlist file, 1-based.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Loc {
    pub file: Option<String>,
    pub line: usize,
    pub col: usize,
}

pub type Result<T> = std::result::Result<T, SpiceError>;
