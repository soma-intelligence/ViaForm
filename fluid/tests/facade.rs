//! JSON facade.

use serde_json::json;
use viaform_fluid::call;

#[test]
fn ops_and_errors() {
    assert_eq!(call("version", &json!({})).unwrap()["lattice"], "D3Q19");
    assert!(
        call("presets", &json!({})).unwrap()["air"]["viscosity"]
            .as_f64()
            .unwrap()
            > 1e-5
    );
    let u = call("units", &json!({"voxel_mm": 1.0, "inlet_velocity": 5.0})).unwrap();
    assert!((u["u_lattice"].as_f64().unwrap() - 0.1 / 3f64.sqrt()).abs() < 1e-12);
    assert_eq!(call("nope", &json!({})).unwrap_err().code, "unknown_op");
    assert_eq!(
        call("run", &json!({"domain_mm": [10, 10, 10]}))
            .unwrap_err()
            .code,
        "bad_params"
    );
    assert_eq!(
        call(
            "run",
            &json!({"domain_mm": [1000, 1000, 1000], "voxel_mm": 1, "inlet_velocity": 1})
        )
        .unwrap_err()
        .code,
        "too_large"
    );
    assert_eq!(
        call(
            "run",
            &json!({"domain_mm": [10, 10, 10], "voxel_mm": 1, "inlet_velocity": 1, "mask": [1, 0]})
        )
        .unwrap_err()
        .code,
        "bad_mask"
    );
    assert_eq!(
        call(
            "run",
            &json!({"domain_mm": [10, 10, 10], "voxel_mm": 1, "inlet_velocity": 1, "force_field": [[0, 0, 1]]})
        )
        .unwrap_err()
        .code,
        "bad_mask"
    );
}

#[test]
fn run_a_heated_block_in_water() {
    // A 4 mm cube in a 40 x 16 x 16 mm air channel at 0.5 m/s, held at 40 C, inlet 20 C.
    let r = call(
        "run",
        &json!({
            "domain_mm": [40, 16, 16],
            "voxel_mm": 0.5,
            "fluid": "air",
            "inlet_velocity": 0.5,
            "mach": 0.1,
            "obstacles": [{"type": "box", "min": [10, 6, 6], "max": [14, 10, 10]}],
            "steps": 6000,
            "tolerance": 1e-5,
            "thermal": {"inlet_c": 20, "obstacle_c": 40},
            "field_stride": 4
        }),
    )
    .unwrap();
    println!(
        "{}",
        serde_json::to_string_pretty(&{
            let mut v = r.clone();
            v["fields"] = json!("...");
            v
        })
        .unwrap()
    );
    assert_eq!(r["grid"], json!([80, 32, 32]));
    let drag = r["drag_n"].as_f64().unwrap();
    assert!(drag > 0.0);
    // Re about 150 on a 4 mm cube: cD of a cube is O(1), between 0.5 and 5 with this blockage.
    let cd = r["cd"].as_f64().unwrap();
    assert!(cd > 0.5 && cd < 5.0, "cd {cd}");
    assert!(
        r["lift_n"].as_f64().unwrap().abs() < 0.05 * drag,
        "a symmetric cube has no lift"
    );
    assert!(r["pressure_drop_pa"].as_f64().unwrap() > 0.0);
    assert!(r["max_velocity_ms"].as_f64().unwrap() > 0.5);
    let th = &r["thermal"];
    assert!(
        th["heat_w"].as_f64().unwrap() > 0.0,
        "heat flows into the air"
    );
    assert!(th["max_fluid_c"].as_f64().unwrap() <= 40.0 + 1e-9);
    assert!(th["outlet_mean_c"].as_f64().unwrap() > 20.0);
    assert_eq!(r["fields"]["dims"], json!([20, 8, 8]));
    assert_eq!(
        r["fields"]["velocity_ms"].as_array().unwrap().len(),
        20 * 8 * 8
    );
}

#[test]
fn case_ops() {
    let t = call("templates", &json!({})).unwrap();
    let names: Vec<&str> = t.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["propeller_bench", "external_aero", "channel", "cooling"]);
    assert_eq!(call("template", &json!({"name": "nope"})).unwrap_err().code, "unknown_template");
    let c = call("template", &json!({"name": "external_aero", "params": {"cells_per_length": 8}})).unwrap();
    let v = call("validate", &json!({"case": c})).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    assert!(v["summary"]["steps"].as_u64().unwrap() > 0);
    let e = call("estimate", &json!({"case": c, "mlups_cpu": 40})).unwrap();
    assert_eq!(e["mlups_cpu"], 40.0);
    assert!(e["memory_cpu_gb"].as_f64().unwrap() > 0.0);
    // Errors come back as data from validate and as the first error from estimate.
    let mut bad = c.clone();
    bad["run"]["mach"] = json!(0.5);
    let v = call("validate", &json!({"case": bad})).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["errors"][0]["code"], "mach_too_high");
    assert_eq!(call("estimate", &json!({"case": bad})).unwrap_err().code, "mach_too_high");
    assert_eq!(call("validate", &json!({})).unwrap_err().code, "bad_params");
    assert_eq!(call("validate", &json!({"case": {"domain": 3}})).unwrap_err().code, "bad_case");
    assert_eq!(call("poll", &json!({"job": 999_999})).unwrap_err().code, "unknown_job");
    assert!(call("jobs", &json!({})).unwrap().is_array());
}

#[test]
fn sweep_and_live_params() {
    let c = call("template", &json!({"name": "propeller_bench", "params": {"cells_per_diameter": 8, "levels": 1, "acoustics": false}})).unwrap();
    assert_eq!(c["template"], "propeller_bench");
    // Sweep arguments.
    assert_eq!(call("estimate", &json!({"case": c, "cases": [c], "sweep": {"rpm": [1000]}})).unwrap_err().code, "bad_params");
    assert_eq!(call("estimate", &json!({"case": c, "sweep": {"rpmm": [1000]}})).unwrap_err().code, "bad_params");
    assert_eq!(call("estimate", &json!({"case": c, "sweep": {"factors": []}})).unwrap_err().code, "bad_sweep");
    let e = call("estimate", &json!({"case": c, "sweep": {"factors": [0.9, 1.0, 1.1], "parallel": "sequential"}})).unwrap();
    assert_eq!(e["sweep"]["count"], 3);
    assert_eq!(e["sweep"]["slots"], 1);
    let rpm: Vec<f64> = e["sweep"]["points"].as_array().unwrap().iter().map(|p| p["rpm"].as_f64().unwrap()).collect();
    assert!((rpm[0] - 5400.0).abs() < 1e-9 && (rpm[2] - 6600.0).abs() < 1e-9, "{rpm:?}");
    // A comparison swept at each prop's own speed.
    let two = call("template", &json!({"name": "propeller_bench", "params": {"cells_per_diameter": 8, "levels": 1, "acoustics": false,
        "compare": [{"rpm": 5000}, {"rpm": 8000}]}})).unwrap();
    let e = call("estimate", &json!({"cases": two["cases"], "sweep": {"factors": [0.8, 1.2]}})).unwrap();
    let pts = e["sweep"]["points"].as_array().unwrap();
    assert_eq!(pts.len(), 4);
    assert_eq!(pts[3]["case_index"], 1);
    assert!((pts[3]["rpm"].as_f64().unwrap() - 9600.0).abs() < 1e-9);
    // Poll answers live_seq on every case job.
    let s = call("start", &json!({"case": c})).unwrap();
    let j = s["job"].as_u64().unwrap();
    let p = call("poll", &json!({"job": j, "live_since": 0})).unwrap();
    assert!(p["live_seq"].is_u64());
    call("drop", &json!({"job": j})).unwrap();
}
