//! The link between the electronics and the 3D design: the board becomes a component of the
//! design (board, copper, holes and simple part bodies), tagged with the PCB revision it was
//! built from. Updating rebuilds the bodies inside the same component, so its placement and the
//! joints that hold it in an assembly stay.

use serde::Deserialize;
use serde_json::{Value, json};

use viaform_pcb::Session as Pcb;
use solidcraft_engine::Session as Cad;

#[cfg(test)]
use crate::Workspace;

pub const TAG: &str = "Linked to ViaForm PCB";

#[derive(Deserialize, Clone, Copy)]
struct Pt {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
struct Hole {
    center: Pt,
    diameter: f64,
}

#[derive(Deserialize)]
struct Body {
    reference: String,
    side: String,
    min: Pt,
    max: Pt,
    height: f64,
}

/// What the link reads from the board: `viaform_pcb::engine::link_geometry` plus the merged
/// copper of the outer layers (`viaform_pcb::merged`), millimetres in the board frame (y down).
#[derive(Deserialize)]
struct Geo {
    outline: Vec<Pt>,
    thickness: f64,
    holes: Vec<Hole>,
    bodies: Vec<Body>,
    #[serde(default)]
    copper_merged: std::collections::BTreeMap<String, Vec<Vec<Vec<Pt>>>>,
}

fn geometry(pcb: &Pcb) -> Result<Geo, String> {
    let mut v = viaform_pcb::engine::link_geometry(&pcb.project);
    v["copper_merged"] = viaform_pcb::merged::copper_merged(&pcb.project);
    serde_json::from_value(v).map_err(|e| format!("PCB geometry: {e}"))
}

fn project_name(pcb: &Pcb) -> Option<&str> {
    Some(pcb.project.name.as_str())
}

/// The design component that holds the board.
pub fn component_name(name: Option<&str>) -> String {
    format!("PCB {}", name.filter(|n| !n.is_empty()).unwrap_or("Board"))
}

/// The PCB revision the design's board component was built from, if there is one.
pub fn linked_revision(cad: &mut Cad, pcb: &Pcb) -> Option<u64> {
    let r = cad.execute("component.metadata", &json!({"component": component_name(project_name(pcb))})).ok()?;
    if r.get("description").and_then(Value::as_str) != Some(TAG) {
        return None;
    }
    r.get("revision")?.as_str()?.rsplit('-').next()?.parse().ok()
}

fn exec(cad: &mut Cad, id: &str, v: &Value) -> Result<Value, String> {
    cad.execute(id, v).map_err(|e| e.to_string())
}

fn revision(pcb: &Pcb) -> u64 {
    pcb.revision
}

fn components(cad: &mut Cad) -> Result<Vec<Value>, String> {
    let list = exec(cad, "component.list", &json!({}))?;
    Ok(list.get("components").and_then(Value::as_array).cloned().unwrap_or_default())
}

fn named<'a>(comps: &'a [Value], name: &str) -> Option<&'a Value> {
    comps.iter().find(|c| c.get("name").and_then(Value::as_str) == Some(name))
}

fn bodies(c: &Value) -> Vec<String> {
    c.get("bodies").and_then(Value::as_array).map(|a| a.iter().filter_map(|b| b.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// Builds or rebuilds the board component from the current PCB revision.
pub fn push(cad: &mut Cad, pcb: &Pcb) -> Result<Value, String> {
    let g = geometry(pcb)?;
    let name = component_name(project_name(pcb));
    let revision = revision(pcb);
    let first = {
        let comps = components(cad)?;
        match named(&comps, &name) {
            Some(existing) => {
                let old = bodies(existing);
                exec(cad, "component.activate", &json!({"component": name}))?;
                if !old.is_empty() {
                    exec(cad, "solid.remove", &json!({"bodies": old}))?;
                }
                false
            }
            None => {
                exec(cad, "component.create", &json!({"name": name, "parent": "root", "activate": true, "grounded": false}))?;
                true
            }
        }
    };
    let built = build(&g, cad);
    let _ = exec(cad, "component.activate", &json!({"component": "root"}));
    built?;
    exec(cad, 
        "component.metadata.set",
        &json!({"component": name, "description": TAG, "revision": format!("pcb-{revision}"), "part_number": project_name(pcb).filter(|n| !n.is_empty()).unwrap_or("PCB")}),
    )?;
    Ok(json!({"component": name, "revision": revision, "created": first}))
}

// Geometry, in the component's frame: PCB x to x, PCB y to -y, board bottom at z = 0 and top
// at z = thickness.
const CU: f64 = 0.05;

fn w(q: Pt) -> [f64; 2] {
    [q.x, -q.y]
}

fn ring(r: &[Pt]) -> Vec<[f64; 2]> {
    let mut v: Vec<[f64; 2]> = r.iter().map(|q| w(*q)).collect();
    if v.len() > 1 && v.first() == v.last() {
        v.pop();
    }
    v
}

/// A sketch on the plane z = `z` (world XY axes) holding closed `rings`, extruded by `distance`
/// (`direction` "positive" or "negative") into a new body named `body`.
fn slab(cad: &mut Cad, z: f64, rings: &[Vec<[f64; 2]>], distance: f64, direction: &str, body: &str) -> Result<(), String> {
    exec(cad, "sketch.create", &json!({"plane": {"origin": [0, 0, z], "x_dir": [1, 0, 0], "y_dir": [0, 1, 0]}}))?;
    for r in rings.iter().filter(|r| r.len() >= 3) {
        exec(cad, "sketch.line", &json!({"points": r, "closed": true}))?;
    }
    exec(cad, "sketch.finish", &json!({}))?;
    exec(cad, "solid.extrude", &json!({"distance": distance, "direction": direction, "operation": "new", "body_name": body}))?;
    Ok(())
}

fn build(g: &Geo, cad: &mut Cad) -> Result<(), String> {
    let t = if g.thickness > 0.0 { g.thickness } else { 1.6 };
    // The board: the real outline, extruded by the board thickness.
    slab(cad, 0.0, &[ring(&g.outline)], t, "positive", "PCB Board")?;
    exec(cad, "appearance.assign", &json!({"bodies": ["PCB Board"], "color": "#1f5c3a"}))?;

    // Copper: each merged shape of the outer layers (front from the top up, back from the bottom
    // down), joined into one body.
    let mut copper = false;
    let mut n = 0;
    for (layer, z, dir) in [("F.Cu", t, "positive"), ("B.Cu", 0.0, "negative")] {
        for shape in g.copper_merged.get(layer).into_iter().flatten() {
            let rings: Vec<Vec<[f64; 2]>> = shape.iter().map(|r| ring(r)).collect();
            if rings.first().is_none_or(|r| r.len() < 3) {
                continue;
            }
            let name = if copper { n += 1; format!("PCB Copper part {n}") } else { "PCB Copper".to_string() };
            slab(cad, z, &rings, CU, dir, &name)?;
            if copper {
                exec(cad, "solid.combine", &json!({"target": "PCB Copper", "tools": [name], "operation": "join"}))?;
            }
            copper = true;
        }
    }
    if copper {
        exec(cad, "appearance.assign", &json!({"bodies": ["PCB Copper"], "color": "#c9a54a", "pbr": {"metallic": 1, "roughness": 0.35, "dielectric_ior": 1.5}}))?;
    }

    // Holes (drills, vias, cutouts) at their true diameter, cut through board and copper at once.
    if !g.holes.is_empty() {
        exec(cad, "sketch.create", &json!({"plane": {"origin": [0, 0, -CU - 0.3], "x_dir": [1, 0, 0], "y_dir": [0, 1, 0]}}))?;
        for h in &g.holes {
            exec(cad, "sketch.circle.center", &json!({"center": w(h.center), "radius": h.diameter / 2.0}))?;
        }
        exec(cad, "sketch.finish", &json!({}))?;
        exec(cad, "solid.extrude", &json!({"distance": t + 2.0 * CU + 0.6, "operation": "new", "body_name": "PCB Drills"}))?;
        exec(cad, "solid.combine", &json!({"target": "PCB Board", "tools": ["PCB Drills"], "operation": "cut", "keep_tools": copper}))?;
        if copper {
            exec(cad, "solid.combine", &json!({"target": "PCB Copper", "tools": ["PCB Drills"], "operation": "cut"}))?;
        }
    }

    // Part bodies: a box per part from its extent, on top for the front, hanging under the
    // board for the back.
    for b in &g.bodies {
        let body = format!("PCB {}", b.reference);
        let (x0, x1) = (b.min.x.min(b.max.x), b.min.x.max(b.max.x));
        let (y0, y1) = (-b.min.y.max(b.max.y), -b.min.y.min(b.max.y));
        let h = if b.height > 0.0 { b.height } else { 3.0 };
        let z = if b.side == "back" { -CU - h } else { t + CU };
        exec(cad, "solid.box", &json!({"length": x1 - x0, "width": y1 - y0, "height": h, "corner": [x0, y0, z], "body_name": body}))?;
        exec(cad, "appearance.assign", &json!({"bodies": [body], "color": "#2a2a2c"}))?;
    }
    Ok(())
}

/// The outline's bounding box centre in the component frame (z = 0, the board's bottom).
fn outline_centre(outline: &[Pt]) -> [f64; 3] {
    if outline.is_empty() {
        return [0.0, 0.0, 0.0];
    }
    let fold = |f: fn(f64, f64) -> f64, init: f64, k: fn(&Pt) -> f64| outline.iter().map(k).fold(init, f);
    let (x0, x1) = (fold(f64::min, f64::INFINITY, |p| p.x), fold(f64::max, f64::NEG_INFINITY, |p| p.x));
    let (y0, y1) = (fold(f64::min, f64::INFINITY, |p| p.y), fold(f64::max, f64::NEG_INFINITY, |p| p.y));
    [(x0 + x1) / 2.0, -(y0 + y1) / 2.0, 0.0]
}

// Assembly. Matrices are column-major, `m[col][row]`, as `component.list` writes placements
// (each column of the placement as one row, translation last).

type M4 = [[f64; 4]; 4];

const ID: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn matrix(v: Option<&Value>) -> M4 {
    let mut m = ID;
    let Some(rows) = v.and_then(Value::as_array) else { return m };
    for (c, col) in rows.iter().take(4).enumerate() {
        for (r, x) in col.as_array().into_iter().flatten().take(4).enumerate() {
            m[c][r] = x.as_f64().unwrap_or(m[c][r]);
        }
    }
    m
}

fn mul(a: &M4, b: &M4) -> M4 {
    let mut m = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            m[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}

/// Inverse of an affine placement (3x3 linear part plus translation).
fn inverse(m: &M4) -> M4 {
    let a = |r: usize, c: usize| m[c][r];
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0))
        + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    if det.abs() < 1e-12 {
        return ID;
    }
    let mut inv = ID;
    let cof = |r0: usize, c0: usize| {
        let rs: Vec<usize> = (0..3).filter(|&r| r != r0).collect();
        let cs: Vec<usize> = (0..3).filter(|&c| c != c0).collect();
        let d = a(rs[0], cs[0]) * a(rs[1], cs[1]) - a(rs[0], cs[1]) * a(rs[1], cs[0]);
        if (r0 + c0) % 2 == 0 { d } else { -d }
    };
    for r in 0..3 {
        for c in 0..3 {
            // inverse(r, c) = cofactor(c, r) / det
            inv[c][r] = cof(c, r) / det;
        }
    }
    for r in 0..3 {
        inv[3][r] = -(0..3).map(|k| inv[k][r] * m[3][k]).sum::<f64>();
    }
    inv
}

/// The rotation turning +z onto `n` (unit), as a 3x3 column-major matrix.
fn rotation_to(n: [f64; 3]) -> [[f64; 3]; 3] {
    let d = n[2];
    if d > 0.999_999 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    if d < -0.999_999 {
        // Half a turn about x.
        return [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]];
    }
    // Rodrigues about k = z × n.
    let k = [-n[1], n[0], 0.0];
    let s = (k[0] * k[0] + k[1] * k[1]).sqrt();
    let k = [k[0] / s, k[1] / s, 0.0];
    let (c, v) = (d, 1.0 - d);
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let skew = match (i, j) {
                (0, 1) => -k[2] * s,
                (0, 2) => k[1] * s,
                (1, 0) => k[2] * s,
                (1, 2) => -k[0] * s,
                (2, 0) => -k[1] * s,
                (2, 1) => k[0] * s,
                _ => 0.0,
            };
            let rij = if i == j { c } else { 0.0 } + v * k[i] * k[j] + skew;
            r[j][i] = rij;
        }
    }
    r
}

/// Seats the board's bottom face on a picked face of another part, its z along that face's
/// normal, and holds it there with a rigid group. A body of the design's root is first made into
/// a component of its own, since joints join components.
pub fn mount(cad: &mut Cad, pcb: &Pcb, target: &str, point: [f64; 3], normal: [f64; 3]) -> Result<Value, String> {
    let name = component_name(project_name(pcb));
    let mut comps = components(cad)?;
    let board = named(&comps, &name).ok_or("Send the board to 3D first")?;
    let occ = board.get("occurrences").and_then(Value::as_array).and_then(|o| o.first()).ok_or("Send the board to 3D first")?;
    let occ_name = occ.get("name").and_then(Value::as_str).ok_or("The board has no placement")?.to_string();
    let current = matrix(occ.get("transform"));
    let owner = comps.iter().find(|c| bodies(c).iter().any(|b| b == target)).ok_or("Pick a face of another part")?;
    if owner.get("name").and_then(Value::as_str) == Some(name.as_str()) {
        return Err("Pick a face of another part, not the board".into());
    }
    if owner.get("id").and_then(Value::as_u64) == Some(0) {
        exec(cad, "component.from_bodies", &json!({"bodies": [target]}))?;
        comps = components(cad)?;
    }
    let host = comps
        .iter()
        .find(|c| bodies(c).iter().any(|b| b == target))
        .and_then(|c| c.get("occurrences")?.as_array()?.first()?.get("name")?.as_str().map(String::from))
        .ok_or("That part has no placement")?;

    // Delta = desired * current⁻¹, all in world space.
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt().max(1e-12);
    let rot = rotation_to([normal[0] / len, normal[1] / len, normal[2] / len]);
    let centre = outline_centre(&pcb.project.board.outline.iter().map(|q| Pt { x: viaform_pcb::geom::to_mm(q.x), y: viaform_pcb::geom::to_mm(q.y) }).collect::<Vec<_>>());
    let mut desired = ID;
    for c in 0..3 {
        desired[c][..3].copy_from_slice(&rot[c]);
    }
    for r in 0..3 {
        desired[3][r] = point[r] - (0..3).map(|k| rot[k][r] * centre[k]).sum::<f64>();
    }
    let delta = mul(&desired, &inverse(&current));
    let rows: Vec<Vec<f64>> = (0..3).map(|r| (0..4).map(|c| delta[c][r]).collect()).collect();
    exec(cad, "occurrence.move", &json!({"occurrence": occ_name, "space": "world", "matrix": rows}))?;
    exec(cad, "joint.rigid_group", &json!({"occurrences": [occ_name, host]}))?;
    Ok(json!({"board": occ_name, "host": host}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_turns_z_onto_the_normal() {
        for n in [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.6, 0.0, 0.8], [0.0, 0.0, -1.0]] {
            let r = rotation_to(n);
            for i in 0..3 {
                assert!((r[2][i] - n[i]).abs() < 1e-9, "{n:?} -> {r:?}");
            }
        }
    }

    #[test]
    fn inverse_undoes_a_placement() {
        let r = rotation_to([0.6, 0.0, 0.8]);
        let mut m = ID;
        for c in 0..3 {
            m[c][..3].copy_from_slice(&r[c]);
        }
        m[3] = [3.0, -4.0, 5.0, 1.0];
        let i = mul(&m, &inverse(&m));
        for c in 0..4 {
            for r in 0..4 {
                assert!((i[c][r] - ID[c][r]).abs() < 1e-9);
            }
        }
    }

    fn measure(ws: &mut Workspace, body: &str) -> Value {
        let m = ws.cad_execute("inspect.measure", &json!({"bodies": [body]})).unwrap();
        m["bodies"].as_array().and_then(|b| b.first()).cloned().unwrap_or(m)
    }

    #[test]
    fn board_follows_a_non_rectangular_outline() {
        let mut ws = Workspace::new(false);
        ws.pcb_execute("board.outline.set", json!({"points": [{"x":0,"y":0},{"x":40,"y":0},{"x":40,"y":20},{"x":20,"y":20},{"x":20,"y":40},{"x":0,"y":40}]})).unwrap();
        push(&mut ws.cad, &ws.pcb).unwrap();
        let m = ws.cad_execute("inspect.measure", &json!({"bodies": ["PCB Board"]})).unwrap();
        // L shape: 1200 mm2 x 1.6 mm
        assert!((m["total"]["volume_mm3"].as_f64().unwrap() - 1920.0).abs() < 1.0, "{m}");
    }

    #[test]
    fn holes_are_cut_at_their_true_diameter() {
        let mut ws = Workspace::new(false);
        ws.pcb_execute("board.outline.set", json!({"points": [{"x":0,"y":0},{"x":20,"y":0},{"x":20,"y":20},{"x":0,"y":20}]})).unwrap();
        ws.pcb_execute("board.cutout.add", json!({"center": {"x": 10, "y": 10}, "radius": 1.6})).unwrap();
        push(&mut ws.cad, &ws.pcb).unwrap();
        let m = ws.cad_execute("inspect.measure", &json!({"bodies": ["PCB Board"]})).unwrap();
        let want = (400.0 - std::f64::consts::PI * 1.6 * 1.6) * 1.6;
        assert!((m["total"]["volume_mm3"].as_f64().unwrap() - want).abs() < 0.5, "{m} vs {want}");
    }

    #[test]
    fn back_side_parts_hang_under_the_board() {
        let mut ws = Workspace::new(true);
        let f = ws.pcb.project.board.footprints[0].id;
        let flipped = ws.pcb.project.component(ws.pcb.project.board.footprints[0].component).unwrap().reference.clone();
        ws.pcb_execute("footprint.flip", json!({"id": f})).unwrap();
        push(&mut ws.cad, &ws.pcb).unwrap();
        let t = viaform_pcb::geom::to_mm(ws.pcb.project.board.thickness);
        for c in ws.pcb.project.components.clone() {
            let b = measure(&mut ws, &format!("PCB {}", c.reference));
            let (lo, hi) = (b["bbox"]["min"][2].as_f64().unwrap(), b["bbox"]["max"][2].as_f64().unwrap());
            if c.reference == flipped {
                assert!(hi <= 1e-6, "{} {b}", c.reference);
            } else {
                assert!(lo >= t - 1e-6, "{} {b}", c.reference);
            }
        }
    }

    #[test]
    fn board_goes_to_3d_and_mounts_on_a_face() {
        let mut ws = Workspace::new(true);
        ws.cad_execute("solid.box", &json!({"length": 80, "width": 60, "height": 12, "corner": [0, -60, 0], "body_name": "Enclosure"})).unwrap();
        let r = push(&mut ws.cad, &ws.pcb).unwrap();
        assert_eq!(r["created"], json!(true));
        let rev = ws.pcb_revision();
        assert_eq!(linked_revision(&mut ws.cad, &ws.pcb), Some(rev));
        mount(&mut ws.cad, &ws.pcb, "Enclosure", [30.0, -20.0, 12.0], [0.0, 0.0, 1.0]).unwrap();
        let joints = ws.cad_execute("joint.list", &json!({})).unwrap();
        assert!(joints.to_string().contains("rigid"), "{joints}");

        // A board edit puts the 3D board out of date; updating keeps the joint.
        ws.pcb_execute("board.sync", json!({})).ok();
        ws.pcb_execute("component.add", json!({"kind": "resistor", "position": {"x": 60, "y": 30}})).unwrap();
        assert_eq!(ws.link_state()["out_of_date"], json!(true));
        let r = push(&mut ws.cad, &ws.pcb).unwrap();
        assert_eq!(r["created"], json!(false));
        assert_eq!(ws.link_state()["out_of_date"], json!(false));
        assert_eq!(ws.cad_execute("joint.list", &json!({})).unwrap(), joints);
    }
}
