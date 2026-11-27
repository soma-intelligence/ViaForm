//! Annotations: hole callouts read from the hole features, centre marks, centrelines and notes.

use serde_json::Value;

use crate::engine::Draw;
use crate::model::Sheet;
use crate::scene::Scene;

/// Draws the annotations of `sheet` into `sc`.
pub fn draw(_d: &Draw, _sheet: &Sheet, _sc: &mut Scene) {}

/// Annotations whose edge is gone.
pub fn orphans(_d: &Draw) -> Vec<Value> {
    Vec::new()
}
