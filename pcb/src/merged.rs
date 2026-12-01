//! Merged copper per layer for the board to 3D link: the union of every copper item on a layer
//! (pads, tracks, vias, zone fills), so the 3D side builds a few profiles instead of one per pad.
//! It sits beside `engine::link_geometry` and is read with it.

use crate::copper;
use crate::geom::{to_mm, union_all, Shape};
use crate::model::Project;
use serde_json::{json, Value};

/// The merged copper of the two outer layers (the ones the 3D board shows), in the board frame.
pub fn copper_shapes(p: &Project) -> Vec<(String, Vec<Shape>)> {
    let items = copper::collect(p);
    ["F.Cu", "B.Cu"]
        .into_iter()
        .map(|layer| {
            let layer = layer.to_string();
            let shapes: Vec<Shape> = items.iter().filter(|it| it.on(&layer)).map(|it| it.prim.to_polygon(0)).collect();
            let merged = union_all(&shapes);
            (layer, merged)
        })
        .collect()
}

/// `{"F.Cu": [shape], "B.Cu": [shape], ...}`, each shape `[outer ring, hole rings...]`, each
/// ring a list of `{"x", "y"}` in millimetres.
pub fn copper_merged(p: &Project) -> Value {
    let mut out = serde_json::Map::new();
    for (layer, shapes) in copper_shapes(p) {
        let v: Vec<Value> = shapes
            .iter()
            .map(|s| Value::Array(s.iter().map(|r| Value::Array(r.iter().map(|q| json!({"x": to_mm(q.x), "y": to_mm(q.y)})).collect())).collect()))
            .collect();
        out.insert(layer, Value::Array(v));
    }
    Value::Object(out)
}
