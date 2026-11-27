//! Shared designs for the drawing tests, built with SolidCraft commands.
#![allow(dead_code)]

use serde_json::{Value, json};
use solidcraft_engine::Session;

pub fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A 30 x 20 x 10 box named Block, corner at the origin.
pub fn box_part() -> Session {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 30, "width": 20, "height": 10, "body_name": "Block"}));
    s
}

/// An 80 x 50 x 6 plate with its corner at the origin, two 6.6 mm through holes at (15, 25) and
/// (65, 25), and an M6x1 tapped hole through at (40, 35), threaded 5 deep (a 6 mm plate has no
/// room for the 10 mm thread the plan asked for).
pub fn plate_with_holes() -> Session {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 80, "width": 50, "height": 6, "body_name": "Plate"}));
    for x in [15.0, 65.0] {
        run(&mut s, "solid.hole", json!({"position": [x, 25.0, 6.0], "diameter": 6.6}));
    }
    run(&mut s, "solid.hole", json!({"position": [40.0, 35.0, 6.0], "diameter": 5.0, "thread": "M6x1", "thread_depth": 5}));
    s
}

/// A cylinder of radius 10 and height 60 standing on the origin.
pub fn shaft() -> Session {
    let mut s = Session::default();
    run(&mut s, "solid.cylinder", json!({"radius": 10, "height": 60, "body_name": "Shaft", "operation": "new_body"}));
    s
}

/// The box made a component and moved by [100, 0, 0].
pub fn moved_component() -> Session {
    let mut s = box_part();
    let c = run(&mut s, "component.create", json!({"name": "Moved", "parent": 0, "grounded": false}));
    let component = c["component"].as_u64().unwrap();
    let occurrence = c["occurrence"].as_u64().unwrap();
    run(&mut s, "component.move_bodies", json!({"component": component, "bodies": ["Block"]}));
    run(&mut s, "occurrence.move", json!({"occurrence": occurrence, "translate": [100, 0, 0], "capture": true}));
    s
}
