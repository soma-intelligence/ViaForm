//! The assembly against the open SolidCraft design: body geometry and measured masses for mass
//! properties and interference, joints read from the design's own joints (`joint.inspect`), and
//! joint values pushed back to them (`joint.drive`), so the viewport moves with the assembly.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use solidcraft_engine::Session;

use super::geom::Mesh;
use super::kin::Q;
use super::mass::{BodyGeom, Geometry, v3};
use super::model::{Assembly, Component, Joint, JointType, Limits};

fn exec(cad: &mut Session, id: &str, p: &Value) -> Result<Value, String> {
    cad.execute(id, p).map_err(|e| e.to_string())
}

/// The geometry of every body the assembly names (its own and its linked boards'), with
/// SolidCraft's measured mass and centre, and the BOM's line masses when `bom` is given.
pub fn geometry(cad: &mut Session, asm: &Assembly, bom: Option<&Value>) -> Result<Geometry, String> {
    let mut g = Geometry::default();
    let boards: BTreeSet<&str> = asm.components.iter().filter_map(|c| c.pcb.as_ref()).map(|p| p.component.as_str()).collect();
    if !boards.is_empty() {
        let list = exec(cad, "component.list", &json!({}))?;
        for c in list["components"].as_array().into_iter().flatten() {
            if let Some(n) = c["name"].as_str().filter(|n| boards.contains(n)) {
                let bodies = c["bodies"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_owned)).collect();
                g.component_bodies.insert(n.to_owned(), bodies);
            }
        }
    }
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    for c in &asm.components {
        wanted.extend(g.body_names(c));
    }
    if !wanted.is_empty() {
        let scene = crate::scene::build(cad, None);
        let mut meshes: BTreeMap<String, Mesh> = BTreeMap::new();
        for m in &scene.meshes {
            if wanted.contains(&m.body) {
                let piece = Mesh::from_flat(&m.positions, &m.indices);
                let slot = meshes.entry(m.body.clone()).or_default();
                let base = slot.positions.len() as u32;
                slot.positions.extend(piece.positions);
                slot.triangles.extend(piece.triangles.iter().map(|t| t.map(|i| i + base)));
            }
        }
        let present: Vec<String> = wanted.iter().filter(|b| meshes.contains_key(*b)).cloned().collect();
        let measured = if present.is_empty() { json!({}) } else { exec(cad, "inspect.measure", &json!({"bodies": present}))? };
        let mut by_name: BTreeMap<&str, &Value> = BTreeMap::new();
        for b in measured["bodies"].as_array().into_iter().flatten() {
            if let Some(n) = b["name"].as_str() {
                by_name.insert(n, b);
            }
        }
        for (name, mesh) in meshes {
            let m = by_name.get(name.as_str());
            g.bodies.insert(
                name.clone(),
                BodyGeom {
                    mesh,
                    density_g_cm3: m.and_then(|m| m["density_g_cm3"].as_f64()),
                    measured_mass_kg: m.and_then(|m| m["mass_g"].as_f64()).map(|x| x / 1000.0),
                    measured_center_mm: m.and_then(|m| v3(&m["center_of_mass"])),
                },
            );
        }
    }
    if let Some(b) = bom {
        g.add_bom(b);
    }
    Ok(g)
}

fn range_of(values: &Value) -> Option<(f64, f64)> {
    let v = values.as_array()?.first()?;
    let l = &v["limits"];
    match l {
        Value::Array(a) if a.len() == 2 => Some((a[0].as_f64()?, a[1].as_f64()?)),
        Value::Object(_) => Some((l["min"].as_f64()?, l["max"].as_f64()?)),
        _ => None,
    }
}

fn find_component<'a>(asm: &'a Assembly, side: &Value) -> Option<&'a Component> {
    let occ = side["occurrence_name"].as_str();
    if let Some(c) = occ.and_then(|o| asm.components.iter().find(|c| c.id == o)) {
        return Some(c);
    }
    let names = [occ, side["component_name"].as_str()];
    asm.components.iter().find(|c| names.iter().flatten().any(|n| *n == c.id || *n == c.name))
}

/// What one `mate` did: the warnings to show, the assembly joints added, updated and removed,
/// and the design's current value of each mated joint (asm joint id to deg or mm).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MateReport {
    pub warnings: Vec<String>,
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub values: BTreeMap<String, f64>,
}

/// One design joint the assembly can take, before it is placed in the tree.
struct DesignJoint {
    name: String,
    kind: JointType,
    a: String,
    b: String,
    origin: [f64; 3],
    axis: [f64; 3],
    range: Option<(f64, f64)>,
    value: Option<f64>,
}

fn joint_kind(name: &str, t: &str, warnings: &mut Vec<String>) -> Option<JointType> {
    Some(match t {
        "revolute" => JointType::Revolute,
        "slider" => JointType::Prismatic,
        "rigid" => JointType::Fixed,
        "ball" => JointType::Ball,
        "cylindrical" => {
            warnings.push(format!("{name}: cylindrical taken as revolute (its slide is left out)"));
            JointType::Revolute
        }
        t => {
            warnings.push(format!("{name}: {t} joints have no assembly match; left out"));
            return None;
        }
    })
}

/// The occurrence a joint side sits on, as an assembly component id; a component is added
/// for it when the assembly has none yet.
fn side_component(asm: &mut Assembly, s: &Value, key: &str) -> String {
    if let Some(c) = find_component(asm, s) {
        return c.id.clone();
    }
    let id = s["occurrence_name"].as_str().or(s["component_name"].as_str()).unwrap_or(key).to_owned();
    asm.components.push(Component { id: id.clone(), name: s["component_name"].as_str().unwrap_or("").to_owned(), cad: true, ..Component::default() });
    id
}

/// Takes the design's components (a `component.list` reply), again on every mate: one assembly
/// component per occurrence with the bodies its component has now, the first grounded
/// occurrence as the ground, and the components taken from the design before that it no longer
/// has removed (with the assembly-made joints and mass overrides on them). Components made in
/// the assembly itself stay. Answers the assembly-made joints removed.
fn take_components(asm: &mut Assembly, components: &Value) -> Vec<String> {
    let mut claimed: BTreeSet<String> = BTreeSet::new();
    let mut ground: Option<String> = None;
    for c in components["components"].as_array().into_iter().flatten() {
        let name = c["name"].as_str().unwrap_or("");
        let bodies: Vec<String> = c["bodies"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_owned)).collect();
        for o in c["occurrences"].as_array().into_iter().flatten() {
            let Some(occ) = o["name"].as_str() else { continue };
            // The occurrence's own component, or one the assembly made for the design component
            // by its name (a template whose ids are the design's component names).
            let at = asm.components.iter().position(|x| x.id == occ).or_else(|| {
                asm.components.iter().position(|x| !x.cad && !claimed.contains(&x.id) && (x.id == name || x.name == name) && !asm.components.iter().any(|y| y.id == occ))
            });
            let id = match at {
                Some(i) => {
                    let x = &mut asm.components[i];
                    x.bodies.clone_from(&bodies);
                    x.cad = true;
                    x.id.clone()
                }
                None => {
                    asm.components.push(Component { id: occ.to_owned(), name: name.to_owned(), bodies: bodies.clone(), cad: true, ..Component::default() });
                    occ.to_owned()
                }
            };
            claimed.insert(id.clone());
            if ground.is_none() && o["grounded"].as_bool() == Some(true) {
                ground = Some(id);
            }
        }
    }
    let gone: BTreeSet<String> = asm.components.iter().filter(|x| x.cad && !claimed.contains(&x.id)).map(|x| x.id.clone()).collect();
    asm.components.retain(|x| !gone.contains(&x.id));
    asm.mass_overrides.retain(|m| !gone.contains(&m.component));
    let dropped: Vec<String> = asm.joints.iter().filter(|j| j.cad_joint.is_none() && (gone.contains(&j.parent) || gone.contains(&j.child))).map(|j| j.id.clone()).collect();
    asm.joints.retain(|j| !dropped.contains(&j.id));
    // The design's ground; with none, a ground taken from the design goes (one made in the
    // assembly stays).
    match ground {
        Some(g) => asm.ground = Some(g),
        None => {
            if asm.ground.as_deref().is_some_and(|g| gone.contains(g) || asm.component(g).is_some_and(|c| c.cad)) {
                asm.ground = None;
            }
        }
    }
    dropped
}

fn joint_id_for(asm: &Assembly, taken: &BTreeSet<String>, name: &str) -> String {
    let id: String = name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    if !id.is_empty() && asm.joint(&id).is_none() && !taken.contains(&id) {
        return id;
    }
    let mut n = asm.joints.len() + 1;
    loop {
        let id = format!("joint_{n}");
        if asm.joint(&id).is_none() && !taken.contains(&id) {
            return id;
        }
        n += 1;
    }
}

/// Mates the assembly to the design's joints, from a `joint.inspect` reply and, when given, a
/// `component.list` reply. The design is the source of truth for components (their bodies, the
/// ground, which exist), joint types,
/// origins, axes and ranges; the assembly keeps what only it has (motors, tendons, damping,
/// friction, velocity and effort limits, poses, studies).
///
/// Joints are placed from the ground (or the first component without one), each oriented away
/// from it; a joint whose two sides are already placed closes a loop and is left out with a
/// warning. Joints made in the assembly itself (no `cad_joint`) come first and stay. A mated
/// joint whose design joint is gone is removed with its studies and its pose entries.
pub fn mate(asm: &mut Assembly, inspect: &Value, components: Option<&Value>) -> Result<MateReport, String> {
    let mut r = MateReport::default();
    let mut dropped = Vec::new();
    if let Some(c) = components {
        dropped = take_components(asm, c);
    }
    let mut design: Vec<DesignJoint> = Vec::new();
    for dj in inspect["joints"].as_array().into_iter().flatten() {
        if dj["suppressed"].as_bool() == Some(true) {
            continue;
        }
        let name = dj["name"].as_str().unwrap_or("").to_owned();
        let Some(kind) = joint_kind(&name, dj["type"].as_str().unwrap_or(""), &mut r.warnings) else { continue };
        let a = side_component(asm, &dj["a"], "a");
        let b = side_component(asm, &dj["b"], "b");
        let frame = dj["b"]["frame"].as_object().map(|_| &dj["b"]["frame"]).unwrap_or(&dj["a"]["frame"]);
        let value = dj["values"].as_array().and_then(|v| v.first()).and_then(|v| v["value"].as_f64());
        design.push(DesignJoint {
            name,
            kind,
            a,
            b,
            origin: v3(&frame["origin"]).unwrap_or([0.0; 3]),
            axis: v3(&frame["z"]).unwrap_or([0.0, 0.0, 1.0]),
            range: range_of(&dj["values"]),
            value,
        });
    }

    let old = std::mem::take(&mut asm.joints);
    let (mut own, mut mated): (Vec<Joint>, Vec<Joint>) = old.into_iter().partition(|j| j.cad_joint.is_none());
    // A joint made in the assembly between the same two parts as a design joint (a template
    // the design was built from) becomes that design joint's, keeping its id and drive.
    for d in &design {
        if mated.iter().any(|j| j.cad_joint.as_deref() == Some(d.name.as_str())) {
            continue;
        }
        let same = |j: &Joint| (j.parent == d.a && j.child == d.b) || (j.parent == d.b && j.child == d.a);
        if let Some(k) = own.iter().position(same) {
            let mut j = own.remove(k);
            j.cad_joint = Some(d.name.clone());
            mated.push(j);
        }
    }

    // The tree: the ground (or the first component) and what asm-made joints already place.
    let mut reached: BTreeSet<String> = BTreeSet::new();
    let root = asm.ground.clone().or_else(|| asm.components.first().map(|c| c.id.clone()));
    if let Some(g) = &root {
        reached.insert(g.clone());
    }
    reached.extend(own.iter().map(|j| j.child.clone()));
    let mut placed: Vec<(usize, bool)> = Vec::new(); // (design index, swapped)
    let mut pending: Vec<usize> = (0..design.len()).collect();
    while !pending.is_empty() {
        let mut progress = false;
        let mut left = Vec::new();
        for i in pending {
            let d = &design[i];
            match (reached.contains(&d.a), reached.contains(&d.b)) {
                (true, true) => {
                    r.warnings.push(format!("{}: closes a loop; left out of the physical model (drive it in the design)", d.name));
                    progress = true;
                }
                (true, false) => {
                    reached.insert(d.b.clone());
                    placed.push((i, false));
                    progress = true;
                }
                (false, true) => {
                    reached.insert(d.a.clone());
                    placed.push((i, true));
                    progress = true;
                }
                (false, false) => left.push(i),
            }
        }
        if !progress
            && let Some(&first) = left.first()
        {
            // A chain joined to nothing placed: it floats from its first joint's side a.
            reached.insert(design[first].a.clone());
        }
        pending = left;
    }

    let mut joints: Vec<Joint> = Vec::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for (i, swapped) in placed {
        let d = &design[i];
        let (parent, child) = if swapped { (d.b.clone(), d.a.clone()) } else { (d.a.clone(), d.b.clone()) };
        let found = mated.iter().position(|j| j.cad_joint.as_deref() == Some(d.name.as_str())).map(|k| mated.remove(k));
        let mut j = match found {
            Some(j) => {
                r.updated.push(j.id.clone());
                j
            }
            None => {
                let id = joint_id_for(asm, &taken, &d.name);
                r.added.push(id.clone());
                Joint { id, ..Joint::default() }
            }
        };
        taken.insert(j.id.clone());
        j.kind = d.kind;
        j.parent = parent;
        j.child = child;
        j.origin = d.origin;
        j.axis = d.axis;
        j.cad_joint = Some(d.name.clone());
        let keep = j.limits.take().unwrap_or_default();
        let mut l = Limits { velocity_dps: keep.velocity_dps, velocity_mmps: keep.velocity_mmps, effort_nm: keep.effort_nm, effort_n: keep.effort_n, ..Limits::default() };
        if let Some((lo, hi)) = d.range {
            if d.kind.angular() {
                (l.lower_deg, l.upper_deg) = (Some(lo), Some(hi));
            } else {
                (l.lower_mm, l.upper_mm) = (Some(lo), Some(hi));
            }
        }
        j.limits = (l != Limits::default()).then_some(l);
        if let Some(v) = d.value
            && d.kind.dof() == 1
        {
            r.values.insert(j.id.clone(), v);
        }
        joints.push(j);
    }
    // What the design no longer has goes, with its studies and pose entries.
    let mut gone: Vec<String> = mated.iter().map(|j| j.id.clone()).collect();
    gone.extend(dropped);
    for id in &gone {
        asm.motion_studies.retain(|s| &s.joint != id);
        for p in &mut asm.poses {
            p.q_deg.retain(|k, _| k.split(':').next() != Some(id.as_str()));
        }
    }
    r.removed = gone;
    let mut all = own;
    all.extend(joints);
    asm.joints = all;
    if asm.ground.is_none() {
        r.warnings.push("Nothing is grounded in the design: the assembly floats".into());
    }
    asm.validate()?;
    Ok(r)
}

/// The design's current value of each mated joint (asm joint id to deg or mm), from a
/// `joint.inspect` reply.
pub fn current_values(asm: &Assembly, inspect: &Value) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for dj in inspect["joints"].as_array().into_iter().flatten() {
        let (Some(name), Some(v)) = (dj["name"].as_str(), dj["values"].as_array().and_then(|v| v.first()).and_then(|v| v["value"].as_f64())) else { continue };
        if let Some(j) = asm.joints.iter().find(|j| j.cad_joint.as_deref() == Some(name) && j.kind.dof() == 1) {
            out.insert(j.id.clone(), v);
        }
    }
    out
}

/// The name Fusion gives a new joint of `kind`: a prefix by type and one more than the largest
/// trailing number of any existing name ("Rev1", "Slider2").
pub fn next_joint_name(kind: &str, existing: &[String]) -> String {
    let prefix = match kind {
        "rigid" => "Rigid",
        "revolute" => "Rev",
        "slider" => "Slider",
        "cylindrical" => "Cyl",
        "pin_slot" => "PinSlot",
        "planar" => "Planar",
        "ball" => "Ball",
        _ => "Joint",
    };
    let top = existing
        .iter()
        .filter_map(|n| {
            let digits: String = n.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
            digits.parse::<u64>().ok()
        })
        .max()
        .unwrap_or(0);
    format!("{prefix}{}", top + 1)
}

/// A key of what `mate` reads from the design except the joint values and world frames, so
/// driving a joint keeps the key and any other change (a joint added, edited, suppressed, a
/// component's bodies or ground) changes it.
pub fn inspect_key(inspect: &Value, components: Option<&Value>) -> u64 {
    let mut parts: Vec<Value> = Vec::new();
    for j in inspect["joints"].as_array().into_iter().flatten() {
        let limits: Vec<&Value> = j["values"].as_array().into_iter().flatten().map(|v| &v["limits"]).collect();
        parts.push(json!([j["name"], j["type"], j["suppressed"], j["flip"], j["offset"], j["angle"],
            j["a"]["occurrence_name"], j["b"]["occurrence_name"], j["a"]["snap"], j["b"]["snap"], limits]));
    }
    if let Some(c) = components {
        for c in c["components"].as_array().into_iter().flatten() {
            let occs: Vec<Value> = c["occurrences"].as_array().into_iter().flatten().map(|o| json!([o["name"], o["grounded"]])).collect();
            parts.push(json!([c["name"], c["bodies"], occs]));
        }
    }
    let text = serde_json::to_string(&parts).unwrap_or_default();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Runs `f` with the design at its home pose (every joint at 0) and puts it back afterwards:
/// `edit.checkpoint`, a quiet `joint.drive` to 0 of every joint that moves, `f`, then
/// `edit.restore_checkpoint` whether `f` failed or not. The design's values, undo history and
/// timeline are as they were before the call.
pub fn at_home<T>(cad: &mut Session, f: impl FnOnce(&mut Session) -> Result<T, String>) -> Result<T, String> {
    let cp = exec(cad, "edit.checkpoint", &json!({}))?["checkpoint"].as_u64().ok_or("edit.checkpoint gave no checkpoint")?;
    let result = (|| {
        let list = exec(cad, "joint.list", &json!({}))?;
        for j in list["joints"].as_array().into_iter().flatten() {
            let values = j["values"].as_array().map(Vec::len).unwrap_or(0);
            if j["suppressed"].as_bool() == Some(true) || values == 0 || j["type"] == "rigid" {
                continue;
            }
            // A joint that cannot move (no grounded chain) has nothing to put home.
            let _ = exec(cad, "joint.drive", &json!({"joint": j["id"], "values": vec![0.0; values], "quiet": true}));
        }
        f(cad)
    })();
    let restored = exec(cad, "edit.restore_checkpoint", &json!({"checkpoint": cp}));
    let _ = exec(cad, "edit.restore_checkpoint", &json!({"checkpoint": cp, "forget": true}));
    restored?;
    result
}

/// Drives the design's joints to `q` (the joints mated to one), so the viewport follows. The
/// drives follow the assembly (a scrub, a frame of a study): they leave the design's undo and
/// redo history as it was, so playing a study never wipes the user's edits off the history.
pub fn drive(cad: &mut Session, asm: &Assembly, q: &Q) -> Result<Vec<Value>, String> {
    let undo = std::mem::take(&mut cad.undo);
    let redo = std::mem::take(&mut cad.redo);
    let result = (|| {
        let mut out = Vec::new();
        for j in &asm.joints {
            let (Some(name), Some(v)) = (&j.cad_joint, q.get(&j.id)) else { continue };
            out.push(exec(cad, "joint.drive", &json!({"joint": name, "value": v, "quiet": true}))?);
        }
        Ok(out)
    })();
    cad.undo = undo;
    cad.redo = redo;
    result
}
