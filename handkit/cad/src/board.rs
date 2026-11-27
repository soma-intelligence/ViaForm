//! The carrier board as the PCB workstream publishes it (docs/handkit/pcb/board.json): its
//! outline, thickness and mounting holes, placed on the forearm's palmar tray. When the file
//! is missing, the SPEC numbers stand in (90 x 60 mm, M3 holes 4 mm in from each corner).

use serde_json::Value;

use crate::geom::*;

pub struct Board {
    pub width: f64,
    pub height: f64,
    pub thickness: f64,
    /// Hole centres in board coordinates (x right, y down from the top-left corner).
    pub holes: Vec<[f64; 2]>,
    pub max_top: f64,
    pub max_bottom: f64,
    pub from_file: bool,
}

impl Board {
    /// Board (x, y) on its back face to the hand frame: x along +z from the elbow end (the
    /// USB edge faces the elbow), y (down from the top edge) across the forearm toward radial, so the board's top side faces
    /// palmar without mirroring.
    pub fn to_hand(&self, x: f64, y: f64) -> V3 {
        [y - 0.5 * self.height, crate::forearm::PCB_BACK_Y, crate::forearm::PCB_Z[0] + x]
    }
}

pub fn board() -> Board {
    let path = crate::root().join("docs/handkit/pcb/board.json");
    let v: Option<Value> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
    match v {
        Some(v) => {
            let o = &v["outline"];
            let holes = v["mounting_holes"].as_array().map(|a| a.iter().map(|h| [h["x"].as_f64().unwrap_or(0.0), h["y"].as_f64().unwrap_or(0.0)]).collect()).unwrap_or_default();
            Board {
                width: o["width"].as_f64().unwrap_or(90.0),
                height: o["height"].as_f64().unwrap_or(60.0),
                thickness: o["thickness"].as_f64().unwrap_or(1.6),
                holes,
                max_top: v["max_component_height_top"].as_f64().unwrap_or(22.0),
                max_bottom: v["max_component_height_bottom"].as_f64().unwrap_or(2.5),
                from_file: true,
            }
        }
        None => Board { width: 90.0, height: 60.0, thickness: 1.6, holes: vec![[4.0, 4.0], [86.0, 4.0], [4.0, 56.0], [86.0, 56.0]], max_top: 22.0, max_bottom: 2.5, from_file: false },
    }
}
