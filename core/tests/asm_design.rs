//! Assemble on the user's own design (track A2): mate_cad from joint.inspect and component.list.

use serde_json::{Value, json};
use viaform_core::asm::{Asm, cad};

fn side(occ: &str, origin: [f64; 3], z: [f64; 3]) -> Value {
    let comp = occ.split(':').next().unwrap();
    json!({"occurrence_name": occ, "component_name": comp, "snap": {"point": origin}, "frame": {"origin": origin, "z": z, "x": [0, 1, 0]}})
}

fn rev(name: &str, a: &str, b: &str, at: [f64; 3], value: f64, limits: Value) -> Value {
    json!({"name": name, "type": "revolute", "suppressed": false,
           "values": [{"name": "angle", "value": value, "unit": "deg", "limits": limits}],
           "a": side(a, at, [1.0, 0.0, 0.0]), "b": side(b, at, [1.0, 0.0, 0.0])})
}

/// (component, occurrence, bodies, grounded)
fn parts(list: &[(&str, &str, &[&str], bool)]) -> Value {
    json!({"components": list.iter().map(|(c, o, b, g)| json!({"name": c, "bodies": b, "occurrences": [{"name": o, "grounded": g}]})).collect::<Vec<_>>()})
}

fn base_arm_hand() -> Value {
    parts(&[("Base", "Base:1", &["Base Block"], true), ("Arm", "Arm:1", &["Arm Block"], false), ("Hand", "Hand:1", &["Hand Block"], false)])
}

#[test]
fn mate_orients_each_joint_away_from_the_grounded_part() {
    let mut h = Asm::default();
    let inspect = json!({"joints": [rev("Rev1", "Arm:1", "Base:1", [0.0, 0.0, 10.0], 0.0, json!(null))]});
    h.call("mate_cad", &json!({"inspect": inspect, "components": base_arm_hand()})).unwrap();
    let j = &h.doc.joints[0];
    assert_eq!((j.parent.as_str(), j.child.as_str()), ("Base:1", "Arm:1"));
    assert_eq!(h.doc.ground.as_deref(), Some("Base:1"));
}

#[test]
fn mate_without_a_ground_floats_with_a_warning() {
    let mut h = Asm::default();
    let inspect = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!(null))]});
    let comps = parts(&[("Base", "Base:1", &["Base Block"], false), ("Arm", "Arm:1", &["Arm Block"], false)]);
    let r = h.call("mate_cad", &json!({"inspect": inspect, "components": comps})).unwrap();
    assert_eq!(h.doc.ground, None);
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("Nothing is grounded")), "{r}");
    assert_eq!(h.doc.joints.len(), 1);
}

#[test]
fn mate_leaves_a_loop_closing_joint_out_with_a_warning() {
    let mut h = Asm::default();
    let comps = parts(&[("Base", "Base:1", &["B"], true), ("Crank", "Crank:1", &["C"], false), ("Coupler", "Coupler:1", &["K"], false), ("Rocker", "Rocker:1", &["R"], false)]);
    let inspect = json!({"joints": [
        rev("Rev1", "Base:1", "Crank:1", [0.0, 0.0, 0.0], 0.0, json!(null)),
        rev("Rev2", "Crank:1", "Coupler:1", [0.0, 0.0, 20.0], 0.0, json!(null)),
        rev("Rev3", "Coupler:1", "Rocker:1", [0.0, 60.0, 30.0], 0.0, json!(null)),
        rev("Rev4", "Rocker:1", "Base:1", [0.0, 60.0, 0.0], 0.0, json!(null)),
    ]});
    let r = h.call("mate_cad", &json!({"inspect": inspect, "components": comps})).unwrap();
    assert_eq!(h.doc.joints.len(), 3);
    assert!(h.doc.validate().is_ok());
    let w: Vec<&str> = r["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
    assert!(w.iter().any(|w| w.starts_with("Rev4: closes a loop")), "{w:?}");
}

#[test]
fn mate_removes_joints_gone_from_the_design_with_their_poses_and_studies() {
    let mut h = Asm::default();
    let both = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!(null)),
                                 rev("Rev2", "Arm:1", "Hand:1", [0.0, 0.0, 50.0], 0.0, json!(null))]});
    h.call("mate_cad", &json!({"inspect": both, "components": base_arm_hand()})).unwrap();
    h.call("set_joint", &json!({"id": "rev1", "motor": {"part": "lib:feetech/STS3215"}})).unwrap();
    h.call("save_pose", &json!({"id": "bent", "q_deg": {"rev1": 10.0, "rev2": 20.0}})).unwrap();
    h.call("add_study", &json!({"study": {"id": "s2", "joint": "rev2"}})).unwrap();
    let one = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!(null))]});
    let r = h.call("mate_cad", &json!({"inspect": one})).unwrap();
    assert_eq!(r["removed"], json!(["rev2"]));
    assert_eq!(h.doc.joints.len(), 1);
    assert!(h.doc.joints[0].motor.is_some(), "the motor of a joint still in the design stays");
    assert!(!h.doc.pose("bent").unwrap().q_deg.contains_key("rev2"));
    assert!(h.doc.motion_studies.is_empty());
}

#[test]
fn mate_keeps_joints_made_in_the_assembly() {
    let mut h = Asm::default();
    h.call("template", &json!({"name": "arm"})).unwrap();
    let n = h.doc.joints.len();
    h.call("mate_cad", &json!({"inspect": {"joints": []}})).unwrap();
    assert_eq!(h.doc.joints.len(), n);
}

#[test]
fn mate_clears_a_range_the_design_dropped_and_keeps_velocity_and_effort() {
    let mut h = Asm::default();
    let limited = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!([-45, 90]))]});
    h.call("mate_cad", &json!({"inspect": limited, "components": base_arm_hand()})).unwrap();
    h.call("set_joint", &json!({"id": "rev1", "limits": {"lower_deg": -45.0, "upper_deg": 90.0, "velocity_dps": 100.0}})).unwrap();
    let free = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!(null))]});
    h.call("mate_cad", &json!({"inspect": free})).unwrap();
    let j = &h.doc.joints[0];
    assert_eq!(j.range(), None);
    assert_eq!(j.limits.as_ref().unwrap().velocity_dps, Some(100.0));
}

#[test]
fn mate_fills_bodies_and_takes_the_design_values() {
    let mut h = Asm::default();
    let inspect = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 30.0, json!([-45, 90]))]});
    h.call("mate_cad", &json!({"inspect": inspect, "components": base_arm_hand()})).unwrap();
    assert_eq!(h.doc.component("Arm:1").unwrap().bodies, vec!["Arm Block".to_string()]);
    assert_eq!(h.q["rev1"], 30.0);
}

#[test]
fn mate_warns_for_types_without_a_physical_match() {
    let mut h = Asm::default();
    let mut joints = Vec::new();
    for (n, t) in [("PinSlot1", "pin_slot"), ("Planar2", "planar"), ("Parallel3", "parallel")] {
        let mut j = rev(n, "Base:1", "Arm:1", [0.0, 0.0, 0.0], 0.0, json!(null));
        j["type"] = json!(t);
        joints.push(j);
    }
    let r = h.call("mate_cad", &json!({"inspect": {"joints": joints}, "components": base_arm_hand()})).unwrap();
    assert_eq!(r["joints"], 0);
    assert_eq!(r["warnings"].as_array().unwrap().len(), 3, "{r}");
}

#[test]
fn mate_if_changed_skips_a_pose_only_change_but_keeps_the_values() {
    let mut h = Asm::default();
    let at = |v: f64| json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], v, json!(null))]});
    h.call("mate_cad", &json!({"inspect": at(0.0), "components": base_arm_hand(), "if_changed": true})).unwrap();
    let r = h.call("mate_cad", &json!({"inspect": at(25.0), "components": base_arm_hand(), "if_changed": true})).unwrap();
    assert_eq!(r["unchanged"], true);
    assert_eq!(h.q["rev1"], 25.0);
}

#[test]
fn next_joint_name_follows_fusion() {
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(cad::next_joint_name("revolute", &names(&["Rev1", "Slider2"])), "Rev3");
    assert_eq!(cad::next_joint_name("slider", &[]), "Slider1");
    assert_eq!(cad::next_joint_name("pin_slot", &names(&["Rigid1"])), "PinSlot2");
    assert_eq!(cad::next_joint_name("cylindrical", &names(&["Joint7"])), "Cyl8");
}

use viaform_core::Workspace;

/// Base (grounded) under Arm under Hand, revolute Rev1 at z 10 and Rev2 at z 50, both about x.
fn chain(ws: &mut Workspace) {
    let mut run = |id: &str, p: Value| ws.cad_execute(id, &p).unwrap();
    run("component.create", json!({"name": "Base", "grounded": true}));
    run("solid.box", json!({"length": 20, "width": 20, "height": 10, "corner": [-10, -10, 0], "body_name": "Base Block"}));
    run("component.activate", json!({"component": "root"}));
    run("component.create", json!({"name": "Arm", "grounded": false}));
    run("solid.box", json!({"length": 10, "width": 10, "height": 40, "corner": [-5, -5, 10], "body_name": "Arm Block"}));
    run("component.activate", json!({"component": "root"}));
    run("component.create", json!({"name": "Hand", "grounded": false}));
    run("solid.box", json!({"length": 10, "width": 10, "height": 20, "corner": [-5, -5, 50], "body_name": "Hand Block"}));
    run("component.activate", json!({"component": "root"}));
    let o = |occ: &str, z: f64| json!({"occurrence": occ, "point": [0, 0, z], "z": [1, 0, 0], "x": [0, 1, 0]});
    run("joint.create", json!({"type": "revolute", "a": o("Base", 10.0), "b": o("Arm", 10.0), "flip": true, "name": "Rev1"}));
    run("joint.create", json!({"type": "revolute", "a": o("Arm", 50.0), "b": o("Hand", 50.0), "flip": true, "name": "Rev2"}));
}

fn design_value(ws: &mut Workspace, name: &str) -> f64 {
    let list = ws.cad_execute("joint.list", &json!({})).unwrap();
    let j = list["joints"].as_array().unwrap().iter().find(|j| j["name"] == name).unwrap().clone();
    j["values"][0]["value"].as_f64().unwrap()
}

#[test]
fn mate_reads_frames_at_home_whatever_pose_the_design_is_in() {
    let mut ws = Workspace::new(false);
    chain(&mut ws);
    let mut a = Asm::default();
    a.call_with_cad("mate_cad", &json!({}), &mut ws.cad).unwrap();
    let home = a.doc.joint("rev2").unwrap().origin;
    ws.cad_execute("joint.drive", &json!({"joint": "Rev1", "value": 90})).unwrap();
    let mut b = Asm::default();
    b.call_with_cad("mate_cad", &json!({}), &mut ws.cad).unwrap();
    let o = b.doc.joint("rev2").unwrap().origin;
    for k in 0..3 {
        assert!((o[k] - home[k]).abs() < 1e-6, "{o:?} vs {home:?}");
    }
    assert!((b.q["rev1"] - 90.0).abs() < 1e-6, "the design's value is the current value");
    assert!((design_value(&mut ws, "Rev1") - 90.0).abs() < 1e-6, "the design stays where the user put it");
}

#[test]
fn analyses_run_on_a_user_design() {
    let mut ws = Workspace::new(false);
    chain(&mut ws);
    let mut a = Asm::default();
    a.call_with_cad("mate_cad", &json!({}), &mut ws.cad).unwrap();
    let m0 = a.call_with_cad("mass_props", &json!({"q": {"rev1": 0, "rev2": 0}}), &mut ws.cad).unwrap();
    assert!(m0["total"]["mass_kg"].as_f64().unwrap() > 0.0);
    let rows = m0["components"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r["mass_kg"].as_f64().unwrap() > 0.0), "{m0}");
    ws.cad_execute("joint.drive", &json!({"joint": "Rev1", "value": 40})).unwrap();
    let m1 = a.call_with_cad("mass_props", &json!({"q": {"rev1": 0, "rev2": 0}}), &mut ws.cad).unwrap();
    assert_eq!(m0["total"]["center_of_mass_mm"], m1["total"]["center_of_mass_mm"], "geometry is read at home");
    let hits = a.call_with_cad("interference", &json!({"include_adjacent": false}), &mut ws.cad).unwrap();
    assert!(hits["pairs"].as_array().unwrap().is_empty(), "{hits}");
    let sweep = a.call_with_cad("motion_study", &json!({"joint": "rev1", "from": -45, "to": 45, "steps": 9}), &mut ws.cad).unwrap();
    assert_eq!(sweep["steps"].as_array().unwrap().len(), 10);
    assert_eq!(a.call_with_cad("export_urdf", &json!({}), &mut ws.cad).unwrap()["check"]["joints"], 2);
    assert_eq!(a.call_with_cad("export_mjcf", &json!({}), &mut ws.cad).unwrap()["check"]["joints"], 2);
}

#[test]
fn pose_study_moves_every_joint_between_two_poses() {
    let mut ws = Workspace::new(false);
    chain(&mut ws);
    let mut a = Asm::default();
    a.call_with_cad("mate_cad", &json!({}), &mut ws.cad).unwrap();
    a.call("save_pose", &json!({"id": "a", "q_deg": {"rev1": 0, "rev2": 0}})).unwrap();
    a.call("save_pose", &json!({"id": "b", "q_deg": {"rev1": 60, "rev2": -30}})).unwrap();
    let r = a.call_with_cad("motion_study", &json!({"from_pose": "a", "to_pose": "b", "steps": 4, "duration_s": 2.0}), &mut ws.cad).unwrap();
    let steps = r["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 5);
    assert_eq!(steps[2]["q"]["rev1"], 30.0);
    assert_eq!(steps[4]["q"]["rev2"], -30.0);
    assert_eq!(steps[4]["time_s"], 2.0);
}

#[test]
fn next_joint_name_reads_the_design() {
    let mut ws = Workspace::new(false);
    chain(&mut ws);
    let mut a = Asm::default();
    let r = a.call_with_cad("next_joint_name", &json!({"type": "slider"}), &mut ws.cad).unwrap();
    assert_eq!(r["name"], "Slider3", "Rev1 and Rev2 are taken");
}

#[test]
fn a_mounted_board_is_just_a_component() {
    let mut ws = Workspace::new(false);
    chain(&mut ws);
    ws.cad_execute("component.create", &json!({"name": "PCB Board", "grounded": false})).unwrap();
    ws.cad_execute("solid.box", &json!({"length": 18, "width": 18, "height": 1.6, "corner": [-9, -9, -1.6], "body_name": "Board"})).unwrap();
    ws.cad_execute("component.activate", &json!({"component": "root"})).unwrap();
    let o = |occ: &str| json!({"occurrence": occ, "point": [0, 0, 0], "z": [0, 0, 1], "x": [1, 0, 0]});
    ws.cad_execute("joint.create", &json!({"type": "rigid", "a": o("Base"), "b": o("PCB Board"), "flip": true, "name": "Rigid3"})).unwrap();
    let mut a = Asm::default();
    a.call_with_cad("mate_cad", &json!({}), &mut ws.cad).unwrap();
    let j = a.doc.joints.iter().find(|j| j.cad_joint.as_deref() == Some("Rigid3")).unwrap();
    assert_eq!(j.kind.name(), "fixed");
    assert!(a.doc.components.iter().any(|c| c.bodies == vec!["Board".to_string()]));
}

// Review findings (2026-11-27).

/// Finding 1: a mate is derived from the design, so it leaves no assembly undo step; and an undo
/// that drops mated joints makes the next `mate_cad {if_changed}` mate again instead of
/// answering `unchanged`.
#[test]
fn mate_leaves_no_undo_step_and_undo_does_not_freeze_a_stale_mate() {
    let mut h = Asm::default();
    h.call("add_component", &json!({"component": {"id": "Tray"}})).unwrap();
    let inspect = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!(null))]});
    let p = json!({"inspect": inspect, "components": base_arm_hand(), "if_changed": true});
    h.call("mate_cad", &p).unwrap();
    assert_eq!(h.doc.joints.len(), 1);
    // The one undo step is the user's add_component; undoing it goes back past the mate.
    h.call("undo", &json!({})).unwrap();
    assert!(h.call("undo", &json!({})).is_err(), "the mate is not an undo step");
    assert!(h.doc.joints.is_empty());
    let r = h.call("mate_cad", &p).unwrap();
    assert!(r.get("unchanged").is_none(), "{r}");
    assert_eq!(h.doc.joints.len(), 1, "the joint the design still has is back");
}

/// Finding 2: scrubbing a study drives the design 200 times without touching its undo history.
#[test]
fn driving_the_design_leaves_its_undo_history_alone() {
    let mut ws = Workspace::new(false);
    chain(&mut ws);
    let mut a = Asm::default();
    a.call_with_cad("mate_cad", &json!({}), &mut ws.cad).unwrap();
    let depth = ws.cad.undo.len();
    let labels: Vec<String> = ws.cad.undo.iter().map(|u| u.label.clone()).collect();
    for i in 0..200 {
        let v = -90.0 + 180.0 * f64::from(i) / 199.0;
        a.call_with_cad("drive", &json!({"q": {"rev1": v, "rev2": -v / 2.0}}), &mut ws.cad).unwrap();
    }
    assert_eq!(ws.cad.undo.len(), depth);
    assert_eq!(ws.cad.undo.iter().map(|u| u.label.clone()).collect::<Vec<_>>(), labels);
    assert!((design_value(&mut ws, "Rev1") - 90.0).abs() < 1e-6, "the design still follows the drive");
}

/// Finding 4: the components follow the design on every mate: a body renamed, a component
/// deleted (then exports work), a ground changed; components made in the assembly stay.
#[test]
fn components_follow_the_design_on_every_mate() {
    let mut h = Asm::default();
    let both = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!(null)),
                                 rev("Rev2", "Arm:1", "Hand:1", [0.0, 0.0, 50.0], 0.0, json!(null))]});
    h.call("mate_cad", &json!({"inspect": both, "components": base_arm_hand()})).unwrap();
    let one = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!(null))]});
    let comps = parts(&[("Base", "Base:1", &["Base Block"], false), ("Arm", "Arm:1", &["Arm Body"], true), ("Grip", "Grip:1", &["Grip Block"], false)]);
    h.call("mate_cad", &json!({"inspect": one, "components": comps})).unwrap();
    let ids: Vec<&str> = h.doc.components.iter().map(|c| c.id.as_str()).collect();
    assert!(!ids.contains(&"Hand:1"), "a component gone from the design goes: {ids:?}");
    assert!(ids.contains(&"Grip:1"), "a component added to the design counts: {ids:?}");
    assert_eq!(h.doc.component("Arm:1").unwrap().bodies, vec!["Arm Body".to_string()], "bodies follow a rename");
    assert_eq!(h.doc.ground.as_deref(), Some("Arm:1"), "the ground follows the design");
    let grip = json!({"joints": [rev("Rev1", "Base:1", "Arm:1", [0.0, 0.0, 10.0], 0.0, json!(null)),
                                 rev("Rev3", "Arm:1", "Grip:1", [0.0, 0.0, 50.0], 0.0, json!(null))]});
    h.call("mate_cad", &json!({"inspect": grip, "components": comps})).unwrap();
    let r = h.call("export_urdf", &json!({})).unwrap();
    assert_eq!(r["check"]["joints"], 2, "{r}");
    // A component made in the assembly stays through later mates.
    h.call("add_component", &json!({"component": {"id": "Tray", "proxy": {"min_mm": [0, 0, 0], "max_mm": [10, 10, 10]}}})).unwrap();
    h.call("mate_cad", &json!({"inspect": grip, "components": comps})).unwrap();
    assert!(h.doc.component("Tray").is_some());
}

/// Finding 5: a design joint renamed keeps its assembly joint (motor, studies, poses), matched by
/// the design's stable joint id; and a frame moved with no other change is a change.
#[test]
fn a_renamed_design_joint_keeps_its_motor_studies_and_poses() {
    let mut h = Asm::default();
    let named = |n: &str, z: f64| {
        let mut j = rev(n, "Base:1", "Arm:1", [0.0, 0.0, z], 0.0, json!(null));
        j["id"] = json!(7);
        json!({"joints": [j]})
    };
    h.call("mate_cad", &json!({"inspect": named("Rev1", 10.0), "components": base_arm_hand(), "if_changed": true})).unwrap();
    h.call("set_joint", &json!({"id": "rev1", "motor": {"part": "lib:feetech/STS3215"}})).unwrap();
    h.call("save_pose", &json!({"id": "up", "q_deg": {"rev1": 30.0}})).unwrap();
    h.call("add_study", &json!({"study": {"id": "s1", "joint": "rev1"}})).unwrap();
    let r = h.call("mate_cad", &json!({"inspect": named("Elbow", 10.0), "components": base_arm_hand(), "if_changed": true})).unwrap();
    assert_eq!(r["removed"], json!([]), "{r}");
    let j = h.doc.joint("rev1").expect("same assembly joint");
    assert_eq!(j.cad_joint.as_deref(), Some("Elbow"));
    assert!(j.motor.is_some());
    assert!(h.doc.pose("up").unwrap().q_deg.contains_key("rev1"));
    assert_eq!(h.doc.motion_studies.len(), 1);
    // The joint's origin moved (a sketch edit): not "unchanged", and the origin follows.
    let r = h.call("mate_cad", &json!({"inspect": named("Elbow", 12.0), "components": base_arm_hand(), "if_changed": true})).unwrap();
    assert!(r.get("unchanged").is_none(), "{r}");
    assert_eq!(h.doc.joint("rev1").unwrap().origin[2], 12.0);
}

/// Finding 5 against a real design: driving alone is not a change, and a joint renamed in the
/// design keeps its assembly joint.
#[test]
fn a_joint_renamed_in_the_design_keeps_its_assembly_joint() {
    let mut ws = Workspace::new(false);
    chain(&mut ws);
    let mut a = Asm::default();
    a.call_with_cad("mate_cad", &json!({"if_changed": true}), &mut ws.cad).unwrap();
    ws.cad_execute("joint.drive", &json!({"joint": "Rev1", "value": 30})).unwrap();
    let r = a.call_with_cad("mate_cad", &json!({"if_changed": true}), &mut ws.cad).unwrap();
    assert_eq!(r["unchanged"], true, "driving alone is not a change: {r}");
    ws.cad_execute("joint.edit", &json!({"joint": "Rev2", "name": "Wrist"})).unwrap();
    let r = a.call_with_cad("mate_cad", &json!({"if_changed": true}), &mut ws.cad).unwrap();
    assert_eq!(r["removed"], json!([]), "{r}");
    assert_eq!(a.doc.joint("rev2").unwrap().cad_joint.as_deref(), Some("Wrist"));
}
