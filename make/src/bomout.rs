//! `bom.csv` priced for the build date, and how much of the bought part of the BOM has a price.

use std::path::Path;

use serde::Serialize;

use crate::check::{Area, Check};
use crate::source::Source;

/// How many bought lines have a price.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Coverage {
    pub bought_lines: usize,
    pub priced: usize,
    /// `priced / bought_lines`, 1 when there is no bought line.
    pub share: f64,
}

fn none() -> Check {
    Check::info(
        "bom.none",
        Area::Bom,
        "No bill of materials",
        "The project has no bill of materials, so the bundle has no bom.csv",
        "Open the Bill of Materials to gather the parts",
    )
    .at("bom", None)
}

/// Writes `bom.csv`, the BOM table rolled up for `built_on`. Without a BOM nothing is written and
/// the `bom.none` info comes back.
pub fn write_bom(src: &Source, built_on: &str, out: &Path) -> Result<Option<Check>, String> {
    let Some(bom) = &src.bom else { return Ok(Some(none())) };
    let text = viaform_bom::export::table(bom, &viaform_bom::rollup(bom, built_on));
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    std::fs::write(out.join("bom.csv"), text).map_err(|e| format!("bom.csv: {e}"))?;
    Ok(None)
}

/// One warning for the bought lines without a price, one for those without a supplier, and the
/// priced coverage. Excluded and made lines are not counted. Without a BOM, the `bom.none` info.
pub fn check_bom(src: &Source, built_on: &str) -> (Vec<Check>, Coverage) {
    let Some(bom) = &src.bom else {
        return (vec![none()], Coverage { bought_lines: 0, priced: 0, share: 1.0 });
    };
    let r = viaform_bom::rollup(bom, built_on);
    let mut bought = 0;
    let mut priced = 0;
    let mut unpriced = Vec::new();
    let mut unsourced = Vec::new();
    for (line, roll) in bom.lines.iter().zip(&r.lines) {
        if line.excluded || roll.made {
            continue;
        }
        bought += 1;
        if roll.unit_price.is_some() {
            priced += 1;
        } else {
            unpriced.push(line.id.clone());
        }
        if roll.supplier.is_none() {
            unsourced.push(line.id.clone());
        }
    }
    let mut checks = Vec::new();
    let count = |n: usize| if n == 1 { "1 bought line".to_string() } else { format!("{n} bought lines") };
    if !unpriced.is_empty() {
        checks.push(
            Check::warning(
                "bom.unpriced",
                Area::Bom,
                &format!("{} without a price", count(unpriced.len())),
                &format!("No price for {}", unpriced.join(", ")),
                "Refresh prices in the Bill of Materials, or type a price",
            )
            .at("bom", unpriced.first().map(String::as_str)),
        );
    }
    if !unsourced.is_empty() {
        checks.push(
            Check::warning(
                "bom.unsourced",
                Area::Bom,
                &format!("{} without a supplier", count(unsourced.len())),
                &format!("No supplier offer for {}", unsourced.join(", ")),
                "Pick a supplier for each, or mark them Made",
            )
            .at("bom", unsourced.first().map(String::as_str)),
        );
    }
    let share = if bought == 0 { 1.0 } else { priced as f64 / bought as f64 };
    (checks, Coverage { bought_lines: bought, priced, share })
}
