//! The `test.*` commands end to end: outputs match their published schemas, records validate as
//! `viaform.measure/1`, malformed input is refused with paths.

use std::path::PathBuf;

use serde_json::{Value, json};
use viaform_measure::MeasureRecord;
use viaform_testlab::commands::{self, COMMANDS};
use viaform_testlab::schema;
use viaform_testlab::signal::synth::{SynthMode, SynthOptions, tap_signal};
use viaform_testlab::signal::wav::{self, SampleFormat};

fn bar_wav(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("viaform-testlab-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    // Aluminium bar 100 x 20 x 5 mm, free-free (Timoshenko, E = 69 GPa).
    let modes = [(2574.82, 0.002), (6982.11, 0.0025), (13377.6, 0.003)]
        .iter()
        .map(|&(f, z)| SynthMode {
            f_hz: f,
            zeta: z,
            amp: 0.2,
            phase: 0.3,
        })
        .collect();
    let mut o = SynthOptions::evenly(48_000.0, modes, 5, 1.0);
    o.snr_db = Some(30.0);
    std::fs::write(
        &path,
        wav::write(48_000, 24, SampleFormat::Pcm, &[tap_signal(&o)]),
    )
    .unwrap();
    path
}

fn run_checked(id: &str, params: &Value) -> Value {
    let out = commands::run(id, params).unwrap_or_else(|e| panic!("{id}: {e}"));
    let s = commands::schema(id).unwrap();
    let errs = schema::validate(&s["output"], &out);
    assert!(
        errs.is_empty(),
        "{id} output does not match its schema: {errs:#?}"
    );
    out
}

#[test]
fn full_workflow() {
    let path = bar_wav("bar.wav");
    let p = path.to_str().unwrap();

    let ing = run_checked("test.ingest", &json!({"wav": p}));
    assert_eq!(ing["hits_kept"], 5);
    assert!(ing["session_id"].as_str().unwrap().starts_with("ts-"));

    let id = run_checked("test.identify", &json!({"wav": p, "spectrum_points": 256}));
    assert_eq!(id["session_id"], ing["session_id"]);
    assert_eq!(id["modes"].as_array().unwrap().len(), 3);
    assert_eq!(id["spectrum"]["db"].as_array().unwrap().len(), 256);
    let f1 = id["modes"][0]["f_hz"].as_f64().unwrap();
    assert!((f1 - 2574.82).abs() / 2574.82 < 0.002);

    // Identification modes go straight into the calibration.
    let cal = run_checked(
        "test.calibrate",
        &json!({
            "model": {"type": "beam", "support": "free", "length_mm": 100, "width_mm": 20,
                      "thickness_mm": 5, "mass_g": 27, "nu": 0.33},
            "params": [{"name": "e_gpa", "initial": 10}],
            "modes": id["modes"],
        }),
    );
    let e = cal["params"][0]["value"].as_f64().unwrap();
    assert!((e - 69.0).abs() / 69.0 < 0.005, "E {e}");
    assert!(cal["astm_e1876"]["delta_pct"].as_f64().unwrap().abs() < 0.5);
    assert!(cal["calibration_id"].as_str().unwrap().starts_with("cal-"));
    // The tied shear modulus is reported, not left as NaN/null.
    let g = cal["params"][1]["value"].as_f64().unwrap();
    assert!((g - e / 2.66).abs() < 1e-9, "{g}");

    let mat = run_checked(
        "test.apply",
        &json!({"calibration": cal, "name": "6061 bar, 2026-11-27 (recalibrated)"}),
    );
    assert!(mat["material"]["id"].as_str().unwrap().starts_with("mat-"));
    assert_eq!(mat["material"]["modulus_kind"], "dynamic");
    assert_eq!(mat["undo"]["params"]["id"], mat["material"]["id"]);
    assert!((mat["material"]["density_kg_m3"].as_f64().unwrap() - 2700.0).abs() < 1e-6);

    let rec = run_checked(
        "test.record",
        &json!({
            "kind": "modal_test", "created_utc": "2026-11-27T18:02:11Z",
            "project": "prj-demo", "revision": "r1", "body": "Bar",
            "identify": id, "mass_g": 27.0, "mass_sigma_g": 0.01,
            "instrument": {"kind": "iphone_microphone", "host": "iPhone18,2"},
            "tap_points_mm": [[50, 10, 5]],
        }),
    );
    let text = serde_json::to_string(&rec["record"]).unwrap();
    let r = MeasureRecord::from_json_validated(&text).unwrap();
    assert_eq!(r.kind(), "modal_test");
    assert_eq!(rec["fingerprint"], json!(r.fingerprint()));
    assert_eq!(
        rec["record"]["content"]["modes"].as_array().unwrap().len(),
        3
    );
    assert_eq!(
        rec["record"]["content"]["raw"][0]["data"]["blob"]["uri"],
        "bar.wav"
    );
    // Writing what was read gives the same bytes.
    assert_eq!(
        MeasureRecord::from_json(&r.to_json()).unwrap().to_json(),
        r.to_json()
    );
}

#[test]
fn deflection_record_validates() {
    let rec = run_checked(
        "test.record",
        &json!({
            "kind": "deflection_test", "created_utc": "2026-11-27T19:00:00Z",
            "project": "prj-demo", "revision": "r1", "method": "dial_gauge",
            "instrument": {"kind": "ble_caliper", "model": "Mitutoyo 543-794B"},
            "points": [{"id": "tip", "load_n": 9.81, "at_mm": [38, 8, 6],
                        "direction": [0, 0, -1], "disp_mm": 0.412, "disp_sigma_mm": 0.005}],
        }),
    );
    let r = MeasureRecord::from_json_validated(&serde_json::to_string(&rec["record"]).unwrap())
        .unwrap();
    assert_eq!(r.kind(), "deflection_test");
    assert!(r.id.starts_with("test-"));
}

#[test]
fn bad_input_names_the_field() {
    let e = commands::run(
        "test.calibrate",
        &json!({"model": {"type": "beam"}, "params": []}),
    )
    .unwrap_err();
    assert!(
        e.details
            .iter()
            .any(|d| d.contains("$.model: missing required field `support`")),
        "{e}"
    );
    assert!(
        e.details
            .iter()
            .any(|d| d.contains("$.params: needs at least 1")),
        "{e}"
    );
    let e = commands::run("test.identify", &json!({"wav": "x.wav", "methd": "fit"})).unwrap_err();
    assert!(
        e.details
            .iter()
            .any(|d| d.contains("unknown field `methd`"))
    );
    let e = commands::run("test.identify", &json!({"wav": "/nonexistent/x.wav"})).unwrap_err();
    assert!(e.message.contains("cannot read"));
    assert!(
        commands::run("test.nope", &json!({}))
            .unwrap_err()
            .message
            .contains("unknown command")
    );
    let e = commands::run(
        "test.record",
        &json!({"kind": "deflection_test", "created_utc": "yesterday", "project": "p", "revision": "r",
                "method": "dic", "points": [{"id": "a", "load_n": 1, "at_mm": [0,0,0],
                "direction": [0,0,1], "disp_mm": 0.1, "disp_sigma_mm": 0.01}]}),
    )
    .unwrap_err();
    assert!(e.message.contains("created_utc"), "{e}");
}

#[test]
fn schemas_are_published_for_every_command() {
    let all = commands::schemas();
    for id in COMMANDS {
        let s = &all[id];
        assert_eq!(s["input"]["type"], "object", "{id}");
        assert_eq!(s["output"]["type"], "object", "{id}");
        assert!(!s["summary"].as_str().unwrap().is_empty());
    }
}
