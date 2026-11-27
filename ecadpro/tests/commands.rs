//! Every command runs on a sample, checks its input, and returns what its output schema says.

use serde_json::{Value, json};
use viaform_ecadpro::commands::{COMMANDS, run, schema};
use viaform_ecadpro::schema::validate;

fn ok(id: &str, p: Value) -> Value {
    let out = run(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"));
    let errs = validate(&schema(id).unwrap()["output"], &out);
    assert!(errs.is_empty(), "{id} output: {errs:?}");
    out
}

const T4: &str = "jlcpcb_4l_jlc04161h_7628";

#[test]
fn every_command_has_a_schema() {
    for c in COMMANDS {
        let s = schema(c).unwrap();
        assert_eq!(s["input"]["type"], "object", "{c}");
        assert!(s["input"]["$defs"]["stackup"].is_object());
        assert!(s["output"].is_object());
    }
    assert!(schema("ecad.nope").is_none());
    assert!(run("ecad.nope", &json!({})).is_err());
}

#[test]
fn stackup_commands() {
    let t = ok("ecad.stackup.templates", json!({}));
    assert_eq!(t["templates"].as_array().unwrap().len(), 4);
    let one = ok("ecad.stackup.templates", json!({"name": T4}));
    let v = ok("ecad.stackup.validate", json!({"stackup": one["stackup"]}));
    assert_eq!(v["valid"], true);
    let e = ok(
        "ecad.stackup.eval",
        json!({"template": T4, "freq_hz": 10e9}),
    );
    let dk = e["layers"][1]["dk"].as_f64().unwrap();
    assert!(dk < 4.4 && dk > 4.0, "{dk}");
    // A broken stackup reports, not fails.
    let mut bad = one["stackup"].clone();
    bad["layers"][1]["thickness_mm"] = json!(-0.1);
    assert_eq!(
        ok("ecad.stackup.validate", json!({"stackup": bad}))["valid"],
        false
    );
}

#[test]
fn impedance_commands() {
    let c = ok(
        "ecad.impedance.calc",
        json!({"geometry": {"structure": "microstrip", "width": 3.081, "h": 1.0, "thickness": 0.0, "er": 2.2}, "freq_hz": 1.0}),
    );
    assert!((c["results"][0]["z0"].as_f64().unwrap() - 50.0).abs() < 0.5);
    let both = ok(
        "ecad.impedance.calc",
        json!({"template": T4, "layer": "F.Cu", "width": 0.35, "method": "both"}),
    );
    assert_eq!(both["results"].as_array().unwrap().len(), 2);
    // The formula ignores the solder mask, the solver models it: a few percent apart.
    let dev = both["deviation_pct"].as_f64().unwrap();
    assert!(dev > 0.0 && dev < 5.0, "{dev}");
    let inner = ok(
        "ecad.impedance.calc",
        json!({"template": T4, "layer": "In1.Cu", "width": 0.2, "method": "both"}),
    );
    assert!(inner["deviation_pct"].as_f64().unwrap().abs() < 8.0);
    assert!(
        inner["results"][0]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("closer to one plane"))
    );
    let s = ok(
        "ecad.impedance.solve",
        json!({"template": T4, "layer": "F.Cu", "width": 0.2, "kind": "diff", "gap": 0.2, "target": 100.0}),
    );
    assert!((s["result"]["z_diff"].as_f64().unwrap() - 100.0).abs() < 1e-6);
    let sec = ok(
        "ecad.impedance.section",
        json!({"x_min": -4.0, "x_max": 4.0, "y_max": 4.0, "regions": [{"x0": -4.0, "x1": 4.0, "y0": 0.0, "y1": 0.2, "er": 4.4}],
               "conductors": [{"x0": -0.15, "x1": 0.15, "y0": 0.2, "y1": 0.235, "net": 0}]}),
    );
    let z = sec["z0"].as_f64().unwrap();
    assert!(z > 50.0 && z < 60.0, "{z}");
}

#[test]
fn diffpair_command() {
    let r = ok(
        "ecad.diffpair.check",
        json!({"template": T4, "rule": {"gap": 0.2, "max_uncoupled": 1.0, "max_skew": 0.1, "z_diff": 120.0, "z_tolerance_pct": 10.0},
               "route": {"p": [{"x": 0, "y": 0.175}, {"x": 10, "y": 0.175}], "n": [{"x": 0, "y": -0.175}, {"x": 10, "y": -0.175}], "width": 0.15, "layer": "F.Cu"}}),
    );
    assert_eq!(r["ok"], true, "{r}");
}

fn bus() -> Value {
    let tr = |y: f64, len: f64| json!([{"layer": "F.Cu", "width": 0.15, "points": [{"x": 0, "y": y}, {"x": len, "y": y}]}]);
    json!([{"name": "A", "tracks": tr(0.0, 30.0)}, {"name": "B", "tracks": tr(3.0, 25.0)}])
}

#[test]
fn length_commands() {
    let g = json!({"name": "g", "nets": ["A", "B"], "target": "longest", "tolerance": {"ps": 0.5}});
    let r = ok(
        "ecad.length.report",
        json!({"template": T4, "nets": bus(), "groups": [g]}),
    );
    assert_eq!(r["groups"][0]["members"][1]["status"], "short");
    let zone =
        json!([{"x": -1, "y": 2.6}, {"x": 31, "y": 2.6}, {"x": 31, "y": 6}, {"x": -1, "y": 6}]);
    let t = ok(
        "ecad.length.tune",
        json!({"template": T4, "nets": bus(), "group": g, "tune": [{"net": "B", "zone": zone}], "meander": {"spacing": 0.2, "side": "left", "style": "trombone"}}),
    );
    assert_eq!(t["after"]["ok"], true, "{}", t["after"]);
    assert!(
        t["tuned"][0]["outcome"]["violations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn bad_input_names_the_field() {
    let e = run(
        "ecad.impedance.solve",
        &json!({"template": T4, "layer": "F.Cu", "width": -1, "target": 50, "colour": 1}),
    )
    .unwrap_err();
    assert!(
        e.details.iter().any(|d| d.contains("width")),
        "{:?}",
        e.details
    );
    assert!(
        e.details.iter().any(|d| d.contains("colour")),
        "{:?}",
        e.details
    );
    let e = run(
        "ecad.impedance.calc",
        &json!({"geometry": {"structure": "microstrip", "width": 0.2}}),
    )
    .unwrap_err();
    assert!(!e.details.is_empty());
    let e = run("ecad.length.tune", &json!({"nets": []})).unwrap_err();
    assert!(e.details.iter().any(|d| d.contains("group")));
}
