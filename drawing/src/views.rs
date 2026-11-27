//! Views: scales, orientations and placement on the sheet.

use std::str::FromStr;

use solidcraft_engine::geom::drawing_view::Scale;

use crate::error::{DrawError, Result};

/// A scale written `paper:model`, such as `"1:2"`.
pub fn parse_scale(text: &str) -> Result<Scale> {
    Scale::from_str(text).map_err(|e| DrawError::params(format!("scale \"{text}\": {}", e.0)))
}
