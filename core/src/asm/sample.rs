//! The sample projects: the desk arm and the HandKit hand as ordinary `.viaform` files. Their
//! parts and joints live in the design (SolidCraft `component.*` and `joint.*`, the way a user
//! builds them) and `assembly.json` is mated from them, so they open, drive and check like any
//! project. `cargo run -p viaform-core --example asm_samples -- apple/Resources/Samples` writes
//! the copies the apps ship.

use std::path::Path;

use serde_json::{Value, json};

use super::math::{V3, cross, norm};
use super::template::{self, SERVO, SERVO_MASS_G};
use super::{Asm, store};
use crate::Workspace;

fn run(ws: &mut Workspace, id: &str, p: Value) -> Result<Value, String> {
    ws.cad_execute(id, &p).map_err(|e| format!("{id}: {e}"))
}

/// A unit vector square to `axis`, the joint frame's x.
fn square_to(axis: V3) -> V3 {
    let pick = if axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let y = cross(axis, pick);
    let x = cross(y, axis);
    let n = norm(x);
    [x[0] / n, x[1] / n, x[2] / n]
}

/// A joint origin on `occurrence` at `point`, z along `axis`.
fn origin(occurrence: &str, point: V3, axis: V3) -> Value {
    json!({"occurrence": occurrence, "point": point, "z": axis, "x": square_to(axis)})
}

/// One joint made in the design, its two origins at the same point, so the parts stay put.
fn joint(ws: &mut Workspace, kind: &str, name: &str, a: &str, b: &str, point: V3, axis: V3, limits: Option<(f64, f64)>) -> Result<(), String> {
    let mut p = json!({"type": kind, "a": origin(a, point, axis), "b": origin(b, point, axis), "flip": true, "name": name, "quiet": true});
    if let Some((lo, hi)) = limits {
        p["limits"] = json!([[lo, hi]]);
    }
    run(ws, "joint.create", p).map(|_| ())
}

fn component(ws: &mut Workspace, name: &str, grounded: bool) -> Result<(), String> {
    run(ws, "component.activate", json!({"component": "root"}))?;
    run(ws, "component.create", json!({"name": name, "grounded": grounded})).map(|_| ())
}

/// Mates `a` to the design, saves the project at `path` with the assembly in it.
fn finish(ws: &mut Workspace, mut a: Asm, path: &Path) -> Result<Value, String> {
    run(ws, "component.activate", json!({"component": "root"}))?;
    let r = a.call_with_cad("mate_cad", &json!({}), &mut ws.cad)?;
    crate::project::save(ws, path)?;
    store::write_into(path, &a.doc)?;
    Ok(json!({"components": a.doc.components.len(), "joints": a.doc.joints.len(), "warnings": r["warnings"]}))
}

/// The desk arm: the template's links as design components (a box each, from its proxy) and
/// its six revolutes as design joints named by the template's ids; the assembly keeps the
/// template's servos (with their mass, so no `bom.json` is needed), poses and studies.
pub fn arm_project(path: &Path) -> Result<Value, String> {
    let mut ws = Workspace::new(false);
    let mut doc = template::arm();
    for c in &mut doc.components {
        for part in c.parts.iter_mut().filter(|p| p.part == SERVO) {
            part.mass_kg = Some(SERVO_MASS_G / 1000.0);
        }
    }
    let ground = doc.ground.clone();
    for c in &doc.components {
        component(&mut ws, &c.id, Some(&c.id) == ground.as_ref())?;
        let p = c.proxy.as_ref().ok_or(format!("{} has no proxy", c.id))?;
        let size = [p.max_mm[0] - p.min_mm[0], p.max_mm[1] - p.min_mm[1], p.max_mm[2] - p.min_mm[2]];
        run(&mut ws, "solid.box", json!({"length": size[0], "width": size[1], "height": size[2], "corner": p.min_mm, "body_name": c.name}))?;
    }
    run(&mut ws, "component.activate", json!({"component": "root"}))?;
    for j in &doc.joints {
        joint(&mut ws, "revolute", &j.id, &j.parent, &j.child, j.origin, j.axis, j.range())?;
    }
    let mut a = Asm::new(doc)?;
    a.call("save_pose", &json!({"id": "tuck", "q_deg": {"shoulder_pan": 0, "shoulder_lift": -30, "elbow": 135, "wrist_pitch": 0, "wrist_roll": 0, "gripper": 0}}))?;
    a.call("add_study", &json!({"study": {"id": "wrist_sweep", "joint": "wrist_pitch", "steps": 40, "pose": "tuck", "duration_s": 3.0}}))?;
    finish(&mut ws, a, path)
}

/// One finger: name, centre along the palm, phalanx lengths (proximal, middle, distal).
const FINGERS: [(&str, f64, [f64; 3]); 4] = [("Index", 11.0, [40.0, 26.0, 20.0]), ("Middle", 32.0, [44.0, 28.0, 21.0]), ("Ring", 53.0, [41.0, 26.0, 20.0]), ("Little", 74.0, [32.0, 20.0, 17.0])];
const PHALANX: [&str; 3] = ["Proximal", "Middle", "Distal"];
const WIDTH: f64 = 18.0;
const PALM: (f64, f64, f64) = (84.0, 22.0, 92.0);

/// The HandKit hand (the Mac sample `DeskSampleHand`, command for command): palm, wrist
/// (grounded), motor pack, four fingers and a thumb of three phalanges, with a revolute at each
/// knuckle, the wrist flex and the motor pack held rigid on the palm.
pub fn hand_project(path: &Path) -> Result<Value, String> {
    let mut ws = Workspace::new(false);
    let (length, depth, height) = PALM;
    component(&mut ws, "Palm", false)?;
    run(&mut ws, "solid.box", json!({"length": length, "width": depth, "height": height, "corner": [0, 0, 0], "body_name": "Palm"}))?;
    component(&mut ws, "Wrist", true)?;
    run(&mut ws, "solid.cylinder", json!({"base": [length / 2.0, depth / 2.0, -46], "axis": [0, 0, 1], "radius": 24, "height": 44, "operation": "new"}))?;
    component(&mut ws, "Motor Pack", false)?;
    for i in 0..4 {
        run(&mut ws, "solid.box", json!({"length": 20, "width": 16, "height": 34, "corner": [f64::from(i) * 21.0 + 1.0, depth + 1.0, 18], "body_name": format!("Motor {}", i + 1)}))?;
    }
    let mut knuckles: Vec<(String, String, String, V3)> = Vec::new();
    for (name, centre, lengths) in FINGERS {
        let mut z = height + 2.0;
        let mut parent = "Palm".to_string();
        for (i, l) in lengths.iter().enumerate() {
            let part = format!("{name} {}", PHALANX[i]);
            component(&mut ws, &part, false)?;
            let x0 = centre - WIDTH / 2.0;
            run(&mut ws, "solid.box", json!({"length": WIDTH, "width": WIDTH, "height": l, "corner": [x0, (depth - WIDTH) / 2.0, z], "body_name": part}))?;
            run(&mut ws, "solid.cylinder", json!({"base": [x0 - 1.0, depth / 2.0, z + WIDTH / 2.0], "axis": [1, 0, 0], "radius": WIDTH / 2.0 + 1.0, "height": WIDTH + 2.0, "operation": "new"}))?;
            let joint_name = format!("{name} {}", ["MCP", "PIP", "DIP"][i]);
            knuckles.push((joint_name, parent.clone(), part.clone(), [centre, depth / 2.0, z + WIDTH / 2.0]));
            parent = part;
            z += l + 2.0;
        }
    }
    // The thumb leaves the palm sideways, its phalanges along -x.
    let mut x = -2.0;
    let mut parent = "Palm".to_string();
    let mut thumb: Vec<(String, String, String, V3)> = Vec::new();
    for (i, l) in [34.0, 26.0, 20.0].into_iter().enumerate() {
        let part = format!("Thumb {}", ["Metacarpal", "Proximal", "Distal"][i]);
        component(&mut ws, &part, false)?;
        run(&mut ws, "solid.box", json!({"length": l, "width": WIDTH, "height": WIDTH + 2.0, "corner": [x - l, (depth - WIDTH) / 2.0, 24], "body_name": part}))?;
        let base = [x - WIDTH / 2.0, depth / 2.0, 23.0];
        run(&mut ws, "solid.cylinder", json!({"base": base, "axis": [0, 0, 1], "radius": WIDTH / 2.0 + 1.0, "height": WIDTH + 4.0, "operation": "new"}))?;
        thumb.push((format!("Thumb {}", ["CMC", "MCP", "IP"][i]), parent.clone(), part.clone(), base));
        parent = part;
        x -= l + 2.0;
    }
    run(&mut ws, "component.activate", json!({"component": "root"}))?;
    joint(&mut ws, "revolute", "Wrist Flex", "Wrist", "Palm", [length / 2.0, depth / 2.0, -2.0], [1.0, 0.0, 0.0], Some((-60.0, 60.0)))?;
    joint(&mut ws, "rigid", "Motor Pack Mount", "Palm", "Motor Pack", [length / 2.0, depth, 18.0], [0.0, 1.0, 0.0], None)?;
    for (name, a, b, at) in &knuckles {
        joint(&mut ws, "revolute", name, a, b, *at, [1.0, 0.0, 0.0], Some((0.0, 90.0)))?;
    }
    for (name, a, b, at) in &thumb {
        joint(&mut ws, "revolute", name, a, b, *at, [0.0, 0.0, 1.0], Some((0.0, 60.0)))?;
    }
    let mut a = Asm::default();
    a.doc.name = "HandKit".into();
    run(&mut ws, "component.activate", json!({"component": "root"}))?;
    a.call_with_cad("mate_cad", &json!({}), &mut ws.cad)?;
    let mut open = serde_json::Map::new();
    let mut fist = serde_json::Map::new();
    for j in a.doc.joints.iter().filter(|j| j.kind.dof() == 1) {
        open.insert(j.id.clone(), json!(0.0));
        let thumb = j.id.starts_with("thumb");
        let curl = if j.id == "wrist_flex" { 0.0 } else if thumb { 50.0 } else { 80.0 };
        fist.insert(j.id.clone(), json!(curl));
    }
    a.call("save_pose", &json!({"id": "open", "q_deg": open}))?;
    a.call("save_pose", &json!({"id": "fist", "q_deg": fist}))?;
    a.call("add_study", &json!({"study": {"id": "index_curl", "joint": "index_mcp", "from": 0, "to": 90, "steps": 30}}))?;
    finish(&mut ws, a, path)
}
