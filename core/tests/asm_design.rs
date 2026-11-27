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
