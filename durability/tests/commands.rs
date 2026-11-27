//! The JSON commands: schemas, validation errors, each command end to end, exact float round
//! trip.

use serde_json::{Value, json};
use viaform_durability::commands::{COMMANDS, run, schema, schemas};

#[test]
fn every_command_has_a_schema() {
    for c in COMMANDS {
        let s = schema(c).unwrap();
        assert!(s["input"].is_object() && s["output"].is_object() && s["summary"].is_string(), "{c}");
    }
    assert_eq!(schemas().as_array().unwrap().len(), COMMANDS.len());
    assert!(run("durability.nope", &json!({})).is_err());
}

#[test]
fn bad_input_names_the_field() {
    let e = run("durability.mean_stress", &json!({"material": "6061", "criterion": "goodmann", "sa": -1, "sm": 0})).unwrap_err();
    assert!(e.details.iter().any(|d| d.starts_with("$.criterion")), "{:?}", e.details);
    assert!(e.details.iter().any(|d| d.starts_with("$.sa")), "{:?}", e.details);
    let e = run("motion.simulate", &json!({"mechanism": {"bodies": [], "joints": []}, "options": {"t_end": 1}})).unwrap_err();
    assert!(e.details.iter().any(|d| d.contains("$.mechanism.bodies")), "{:?}", e.details);
}

#[test]
fn rainflow_and_mean_stress_commands() {
    let r = run("durability.rainflow", &json!({"history": [-2, 1, -3, 5, -1, 3, -4, 4, -2]})).unwrap();
    assert_eq!(r["total_count"], json!(4.0));
    assert_eq!(r["histogram"].as_array().unwrap().len(), 5);
    let mat = json!({"name": "hand", "family": "steel", "su": 600, "sy": 500, "e": 200000, "s_1e3": 540, "se_prime": 250, "n_e": 1e6, "endurance_limit": true, "source": "hand"});
    let r = run("durability.mean_stress", &json!({"material": mat, "criterion": "goodman", "sa": 100, "sm": 150})).unwrap();
    assert!((r["safety_factor"].as_f64().unwrap() - 1.0 / 0.65).abs() < 1e-12);
    assert!((r["equivalent_amplitude"].as_f64().unwrap() - 400.0 / 3.0).abs() < 1e-9);
    let r = run("durability.sn_curve", &json!({"material": "7075", "amplitudes": [200, 100]})).unwrap();
    assert!(r["lives"][0]["life"].as_f64().unwrap() < 5e8);
    let r = run("durability.marin", &json!({"su": 630, "surface": "machined"})).unwrap();
    assert!((r["ka"].as_f64().unwrap() - 0.8175).abs() < 1e-3);
    let r = run("durability.materials", &json!({})).unwrap();
    assert!(r["materials"].as_array().unwrap().iter().any(|m| m["verified"] == json!(false)));
}

#[test]
fn life_command_round_trips_exactly() {
    let r = run(
        "durability.life",
        &json!({"material": "Al 6061-T6", "marin": {"surface": "machined", "reliability": 0.9}, "history": {"kind": "uniaxial", "s": [0, 140.3, -20.7, 160.1, 0]}, "target_repeats": 1e5}),
    )
    .unwrap();
    let text = serde_json::to_string(&r).unwrap();
    let back: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(back, r, "float_roundtrip keeps every digit");
    assert!(r["damage_per_repeat"].as_f64().unwrap() > 0.0);
}

#[test]
fn plasticity_command() {
    let r = run(
        "durability.plasticity",
        &json!({
            "model": {"type": "bar", "nodes": [0, 50, 100], "elements": [{"nodes": [0, 1], "area": 10}, {"nodes": [1, 2], "area": 10}],
                      "material": {"e": 200000, "nu": 0.3, "sy": 250, "h": 2020.2}, "supports": [{"node": 0}], "loads": [{"node": 2, "force": 3000}]},
            "options": {"steps": 6},
            "monitor": [{"node": 2}]
        }),
    )
    .unwrap();
    assert_eq!(r["converged"], json!(true));
    let u = r["path"].as_array().unwrap().last().unwrap()["u"][0].as_f64().unwrap();
    let et = 200000.0 * 2020.2 / (200000.0 + 2020.2);
    assert!((u - 100.0 * (250.0 / 200000.0 + 50.0 / et)).abs() < 1e-8, "{u}");
}

fn pendulum() -> Value {
    json!({
        "gravity": [0, -9.81, 0],
        "bodies": [{"name": "bob", "mass": 1, "inertia": [1e-4, 1e-4, 1e-4], "position": [0.5, -0.866025403784, 0]}],
        "joints": [{"name": "pivot", "type": "revolute", "body_a": "ground", "body_b": "bob", "point": [0, 0, 0], "axis": [0, 0, 1]}]
    })
}

#[test]
fn motion_commands() {
    let r = run("motion.simulate", &json!({"mechanism": pendulum(), "options": {"t_end": 0.2, "dt": 0.002}})).unwrap();
    assert_eq!(r["t"].as_array().unwrap().len(), 101);
    let r = run(
        "motion.loads",
        &json!({
            "mechanism": pendulum(),
            "options": {"t_end": 1.0, "dt": 0.002},
            "joint": "pivot",
            "unit": [{"channel": "fx", "stress": [2.0, 0, 0, 0, 0, 0]}, {"channel": "fy", "stress": [0, 0, 0, 1.5, 0, 0]}],
            "fatigue": {"material": "PLA printed", "target_repeats": 1e6}
        }),
    )
    .unwrap();
    assert_eq!(r["loads"]["channels"].as_array().unwrap().len(), 6);
    assert!(r["fatigue"]["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("not verified")));
    assert!(run("motion.schema", &json!({})).unwrap()["properties"]["bodies"].is_object());
}
