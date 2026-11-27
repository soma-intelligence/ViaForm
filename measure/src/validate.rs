//! Validation errors and the shared checks every part of a record uses.

use std::collections::HashSet;
use std::fmt;

use crate::time;
use crate::uncertainty::{Measured, Uncertainty};
use crate::units::Quantity;

/// One problem found in a record, located by a dotted path (`content.modes[2].frequency`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub path: String,
    pub message: String,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// Every problem found in a record, in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationErrors(pub Vec<ValidationError>);

impl ValidationErrors {
    /// True when some error sits at `path` (exact match).
    pub fn has(&self, path: &str) -> bool {
        self.0.iter().any(|e| e.path == path)
    }
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid measure record ({} problem", self.0.len())?;
        if self.0.len() != 1 {
            f.write_str("s")?;
        }
        f.write_str(")")?;
        for e in &self.0 {
            write!(f, "\n  {e}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

/// Longest persistent name accepted (same bound as the SolidCraft reader).
pub const MAX_NAME_LEN: usize = 1 << 20;

/// Collects errors while walking a record.
#[derive(Default)]
pub(crate) struct Ctx {
    pub errors: Vec<ValidationError>,
}

impl Ctx {
    pub fn err(&mut self, path: &str, message: impl Into<String>) {
        self.errors.push(ValidationError {
            path: path.to_string(),
            message: message.into(),
        });
    }

    pub fn non_empty(&mut self, path: &str, s: &str) {
        if s.trim().is_empty() {
            self.err(path, "is required and must not be empty");
        } else if s.len() > MAX_NAME_LEN {
            self.err(
                path,
                format!("is {} bytes long, the limit is {MAX_NAME_LEN}", s.len()),
            );
        }
    }

    pub fn finite(&mut self, path: &str, v: f64) -> bool {
        if v.is_finite() {
            true
        } else {
            self.err(path, "must be a finite number");
            false
        }
    }

    pub fn positive(&mut self, path: &str, v: f64) {
        if self.finite(path, v) && v <= 0.0 {
            self.err(path, format!("must be positive (got {v})"));
        }
    }

    pub fn fraction(&mut self, path: &str, v: f64) {
        if self.finite(path, v) && !(0.0..=1.0).contains(&v) {
            self.err(path, format!("must lie between 0 and 1 (got {v})"));
        }
    }

    pub fn point(&mut self, path: &str, p: &[f64]) {
        if p.iter().any(|x| !x.is_finite()) {
            self.err(path, "coordinates must be finite numbers");
        }
    }

    pub fn unit_vector(&mut self, path: &str, v: &[f64; 3]) {
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if !n.is_finite() || (n - 1.0).abs() > 1e-3 {
            self.err(path, format!("must be a unit vector (length {n:.6})"));
        }
    }

    pub fn timestamp(&mut self, path: &str, s: &str) {
        if !time::is_timestamp(s) {
            self.err(
                path,
                format!("`{s}` is not an RFC 3339 timestamp (2026-11-27T18:02:11Z)"),
            );
        }
    }

    pub fn date(&mut self, path: &str, s: &str) {
        if !time::is_date(s) {
            self.err(path, format!("`{s}` is not a date (YYYY-MM-DD)"));
        }
    }

    pub fn sha256(&mut self, path: &str, s: &str) {
        let ok = s.strip_prefix("sha256:").is_some_and(|h| {
            h.len() == 64 && h.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        });
        if !ok {
            self.err(
                path,
                "must be `sha256:` followed by 64 lower-case hex digits",
            );
        }
    }

    /// Checks ids are non-empty and unique; returns the set.
    pub fn unique_ids<'a>(
        &mut self,
        path: &str,
        ids: impl Iterator<Item = &'a str>,
    ) -> HashSet<&'a str> {
        let mut seen = HashSet::new();
        for (i, id) in ids.enumerate() {
            let p = format!("{path}[{i}].id");
            self.non_empty(&p, id);
            if !seen.insert(id) {
                self.err(&p, format!("duplicate id `{id}`"));
            }
        }
        seen
    }

    pub fn uncertainty(&mut self, path: &str, u: &Uncertainty) {
        let p = format!("{path}.standard");
        if self.finite(&p, u.standard) && u.standard <= 0.0 {
            self.err(
                &p,
                format!("standard uncertainty must be positive (got {})", u.standard),
            );
        }
        let pk = format!("{path}.k");
        if self.finite(&pk, u.k) && !(u.k > 0.0 && u.k <= 10.0) {
            self.err(
                &pk,
                format!("coverage factor must lie in (0, 10] (got {})", u.k),
            );
        }
        if let Some(dof) = u.dof {
            self.positive(&format!("{path}.dof"), dof);
        }
        for (i, c) in u.budget.iter().enumerate() {
            let pc = format!("{path}.budget[{i}]");
            self.non_empty(&format!("{pc}.source"), &c.source);
            let ps = format!("{pc}.standard");
            if self.finite(&ps, c.standard) && c.standard <= 0.0 {
                self.err(
                    &ps,
                    format!("component must be positive (got {})", c.standard),
                );
            }
        }
        if let Some(rss) = u.budget_rss()
            && u.standard.is_finite()
            && rss.is_finite()
            && rss > u.standard * 1.01
        {
            self.err(
                    &p,
                    format!(
                        "standard uncertainty {} is smaller than its own budget (root sum of squares {rss:.6})",
                        u.standard
                    ),
                );
        }
    }

    /// A measured value of a given quantity; `need_u` makes the uncertainty mandatory.
    pub fn measured(&mut self, path: &str, m: &Measured, quantity: Quantity, need_u: bool) {
        if m.unit.quantity() != quantity {
            self.err(
                &format!("{path}.unit"),
                format!(
                    "unit `{}` measures {}, expected {} (for example `{}`)",
                    m.unit,
                    m.unit.quantity(),
                    quantity,
                    quantity.si_unit()
                ),
            );
        }
        self.finite(&format!("{path}.value"), m.value);
        match &m.uncertainty {
            Some(u) => self.uncertainty(&format!("{path}.uncertainty"), u),
            None if need_u => self.err(
                &format!("{path}.uncertainty"),
                "is required for a measured value",
            ),
            None => {}
        }
    }
}
