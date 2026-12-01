//! `viaform-spice`: a circuit simulator written from public manuals and the published
//! literature (modified nodal analysis, Newton-Raphson with junction limiting, gmin and
//! source stepping, trapezoidal and Gear integration with truncation-error step control).
//!
//! ```
//! let r = viaform_spice::run_text("divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.op\n").unwrap();
//! let v = r.op.unwrap().nodes["v(out)"];
//! assert!((v - 5.0).abs() < 1e-9);
//! ```

pub mod analysis;
pub mod circuit;
pub mod commands;
pub mod elaborate;
pub mod engine;
pub mod error;
pub mod expr;
pub mod meas;
pub mod models;
pub mod output;
pub mod parse;
pub mod schema;
pub mod sparse;
pub mod tran;

use std::path::Path;

pub use circuit::Circuit;
pub use error::{ErrorKind, Result, SpiceError};
pub use output::{Dataset, SimResult, Trace};
pub use parse::{FsResolver, NoInclude, Resolver};

/// Parses and elaborates a netlist into a flat circuit.
pub fn parse_netlist(text: &str, file: Option<&str>, resolver: &dyn Resolver) -> Result<Circuit> {
    let deck = parse::parse(text, file, resolver)?;
    elaborate::elaborate(&deck)
}

/// Runs every analysis of a circuit.
pub fn simulate(ckt: &Circuit) -> Result<SimResult> {
    analysis::run(ckt)
}

/// Parses and runs netlist text; `.include` is resolved from the current directory.
pub fn run_text(text: &str) -> Result<SimResult> {
    let ckt = parse_netlist(text, None, &FsResolver { base: None })?;
    simulate(&ckt)
}

/// Parses and runs a netlist file; includes are relative to it.
pub fn run_file(path: &Path) -> Result<SimResult> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| SpiceError::new(ErrorKind::Io, format!("{}: {e}", path.display())))?;
    let name = path.display().to_string();
    let ckt = parse_netlist(&text, Some(&name), &FsResolver { base: path.parent().map(Path::to_path_buf) })?;
    simulate(&ckt)
}
