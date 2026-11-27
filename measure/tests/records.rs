//! Whole-record tests: the example files, reading, versioning, validation, fingerprint, sharing.
//!
//! `VIAFORM_MEASURE_REGEN=1 cargo test` rewrites `examples/*.json` in the writer's canonical form.

use std::path::PathBuf;

use serde_json::{Value, json};
use viaform_measure::*;

const KINDS: [&str; 5] = [
    "scan",
    "modal_test",
    "deflection_test",
    "inspection",
    "sensor_stream",
];

fn example_path(kind: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(format!("{kind}.json"))
}

fn example_text(kind: &str) -> String {
    std::fs::read_to_string(example_path(kind)).unwrap()
}

fn example(kind: &str) -> MeasureRecord {
    MeasureRecord::from_json(&example_text(kind)).unwrap_or_else(|e| panic!("{kind}: {e}"))
}

/// Parse an example as JSON, edit it, and read it back as a record.
fn edited(kind: &str, edit: impl FnOnce(&mut Value)) -> Result<MeasureRecord, ReadError> {
    let mut v: Value = serde_json::from_str(&example_text(kind)).unwrap();
    edit(&mut v);
    MeasureRecord::from_json(&v.to_string())
}

fn errors_of(r: &MeasureRecord) -> ValidationErrors {
    r.validate().expect_err("record should be invalid")
}

#[test]
fn examples_regenerate_when_asked() {
    if std::env::var_os("VIAFORM_MEASURE_REGEN").is_none() {
        return;
    }
    for kind in KINDS {
        std::fs::write(example_path(kind), example(kind).to_json()).unwrap();
    }
}

#[test]
fn every_example_reads_validates_and_has_its_kind() {
    for kind in KINDS {
        let r = example(kind);
        assert_eq!(r.kind(), kind);
        assert_eq!(r.schema, SCHEMA);
        if let Err(e) = r.validate() {
            panic!("{kind}: {e}");
        }
    }
}

#[test]
fn examples_are_in_canonical_written_form() {
    if std::env::var_os("VIAFORM_MEASURE_REGEN").is_some() {
        return;
    }
    for kind in KINDS {
        assert_eq!(
            example(kind).to_json(),
            example_text(kind),
            "{kind}: run with VIAFORM_MEASURE_REGEN=1"
        );
    }
}

#[test]
fn round_trip_is_byte_stable() {
    for kind in KINDS {
        let r = example(kind);
        let once = r.to_json();
        let back = MeasureRecord::from_json(&once).unwrap();
        assert_eq!(back, r, "{kind}");
        assert_eq!(back.to_json(), once, "{kind}");
    }
}

/// Floats whose shortest form needs all 17 digits read back to the same bits, so the bytes and
/// the fingerprint (the dedup key) survive a save and reopen. Needs serde_json's
/// `float_roundtrip` feature: without it the last digit of some of these drifts.
#[test]
fn awkward_floats_read_back_exactly() {
    for x in [
        0.1 + 0.2,
        1.0 / 3.0,
        // Each of these reads back one unit in the last place off without `float_roundtrip`.
        985.6906946328695,
        212.91890726713459,
        92.42132512813595,
        441.66130716816645,
        972.6104788033849,
    ] {
        // Set in memory, not through JSON: the parse under test must be the read back.
        let mut r = example("modal_test");
        r.conditions
            .as_mut()
            .unwrap()
            .temperature
            .as_mut()
            .unwrap()
            .value = x;
        let text = r.to_json();
        let back = MeasureRecord::from_json(&text).unwrap();
        assert_eq!(back, r, "{x:e}");
        assert_eq!(back.to_json(), text, "{x:e}");
        assert_eq!(back.fingerprint(), r.fingerprint(), "{x:e}");
    }
}

#[test]
fn built_in_code_record_round_trips() {
    let content = Measurement::DeflectionTest(DeflectionTestContent {
        method: DeflectionMethod::Caliper,
        support: Support {
            kind: SupportKind::Free,
            target: None,
        },
        points: vec![DeflectionPoint {
            id: "p".into(),
            load: Measured::with_u(1.0 / 3.0, Unit::Newton, 0.01, 2.0),
            at_mm: [0.1, 0.2, 0.3],
            direction: [0.0, 0.0, 1.0],
            displacement: Measured::with_u(0.123456789012345, Unit::Millimetre, 0.001, 2.0),
            instrument: "c".into(),
            anchor: None,
        }],
        raw: vec![],
    });
    let mut r = MeasureRecord::new(
        "id-1",
        "2026-11-27T12:00:00Z",
        Producer {
            app: "test".into(),
            version: "1".into(),
            engine: None,
        },
        Consent::local_only("2026-11-27"),
        content,
    );
    r.model = Some(ModelLink {
        project: "p".into(),
        revision: "1".into(),
        anchor: None,
    });
    r.instruments.push(Instrument {
        id: "c".into(),
        kind: InstrumentKind::ManualEntry,
        model: None,
        serial: None,
        firmware: None,
        host: None,
        resolution: None,
        calibration: None,
        settings: Default::default(),
    });
    r.validate().unwrap();
    let back = MeasureRecord::from_json(&r.to_json()).unwrap();
    assert_eq!(back, r);
}

// ------------------------------------------------------------------ versions

#[test]
fn newer_schema_is_refused_with_a_clear_message() {
    let err = edited("scan", |v| v["schema"] = json!("viaform.measure/2")).unwrap_err();
    assert!(matches!(err, ReadError::NewerSchema { found: 2 }));
    assert_eq!(
        err.to_string(),
        "this record uses viaform.measure/2, newer than this version of ViaForm can read (viaform.measure/1); \
         update ViaForm to open it"
    );
}

#[test]
fn newer_schema_is_refused_even_with_unknown_fields() {
    // A v2 record may hold fields v1 does not know: the version check must come first.
    let err = edited("scan", |v| {
        v["schema"] = json!("viaform.measure/7");
        v["new_v7_field"] = json!(true);
    })
    .unwrap_err();
    assert!(matches!(err, ReadError::NewerSchema { found: 7 }));
}

#[test]
fn foreign_missing_and_old_schemas() {
    let err = edited("scan", |v| v["schema"] = json!("viaform.test-record/1")).unwrap_err();
    assert!(matches!(err, ReadError::ForeignSchema(_)), "{err}");
    let err = edited("scan", |v| v["schema"] = json!("viaform.measure/01")).unwrap_err();
    assert!(matches!(err, ReadError::ForeignSchema(_)), "{err}");
    let err = edited("scan", |v| {
        v.as_object_mut().unwrap().remove("schema");
    })
    .unwrap_err();
    assert!(matches!(err, ReadError::MissingSchema));
    assert!(err.to_string().contains("expected \"viaform.measure/1\""));
    let err = edited("scan", |v| v["schema"] = json!("viaform.measure/0")).unwrap_err();
    assert!(matches!(err, ReadError::UnsupportedVersion(0)));
    assert!(matches!(
        MeasureRecord::from_json("[1, 2]"),
        Err(ReadError::NotAnObject)
    ));
    assert!(matches!(
        MeasureRecord::from_json("{nope"),
        Err(ReadError::Json(_))
    ));
}

#[test]
fn unknown_fields_are_refused() {
    let err = edited("scan", |v| v["colour"] = json!("red")).unwrap_err();
    assert_eq!(
        err.to_string(),
        "unknown top-level field `colour` in a viaform.measure/1 record"
    );
    let err = edited("scan", |v| v["content"]["colour"] = json!("red")).unwrap_err();
    assert!(err.to_string().contains("unknown field `colour`"), "{err}");
}

#[test]
fn kind_and_content_must_agree() {
    let err = edited("scan", |v| v["kind"] = json!("modal_test")).unwrap_err();
    assert!(matches!(err, ReadError::Json(_)), "{err}");
    let err = edited("scan", |v| v["kind"] = json!("weather")).unwrap_err();
    assert!(err.to_string().contains("weather"), "{err}");
}

#[test]
fn unit_aliases_read_and_write_canonical() {
    let r = edited("scan", |v| {
        v["conditions"]["temperature"]["unit"] = json!("°C")
    })
    .unwrap();
    assert!(r.to_json().contains("\"unit\": \"degC\""));
    let err = edited("scan", |v| {
        v["conditions"]["temperature"]["unit"] = json!("kelvins")
    })
    .unwrap_err();
    assert!(err.to_string().contains("unknown unit `kelvins`"), "{err}");
}

// ------------------------------------------------------------------ fingerprint

#[test]
fn fingerprint_ignores_identity_and_key_order() {
    let r = example("inspection");
    let fp = r.fingerprint();
    assert!(fp.starts_with("sha256:") && fp.len() == 71);
    let mut again = r.clone();
    again.id = "another-import".into();
    again.created_utc = "2027-01-01T00:00:00Z".into();
    assert_eq!(again.fingerprint(), fp);

    // Same content, keys in another order in the source text.
    let v: Value = serde_json::from_str(&example_text("inspection")).unwrap();
    let mut reordered = serde_json::Map::new();
    let obj = v.as_object().unwrap();
    let mut keys: Vec<_> = obj.keys().cloned().collect();
    keys.reverse();
    for k in keys {
        reordered.insert(k.clone(), obj[&k].clone());
    }
    let r2 = MeasureRecord::from_json(&Value::Object(reordered).to_string()).unwrap();
    assert_eq!(r2.fingerprint(), fp);
}

#[test]
fn fingerprint_changes_with_content() {
    let r = example("modal_test");
    let mut changed = r.clone();
    if let Measurement::ModalTest(c) = &mut changed.measurement {
        c.modes[0].frequency.value += 0.1;
    }
    assert_ne!(changed.fingerprint(), r.fingerprint());
    let fps: std::collections::HashSet<_> =
        KINDS.iter().map(|k| example(k).fingerprint()).collect();
    assert_eq!(fps.len(), KINDS.len());
}

// ------------------------------------------------------------------ validation

#[test]
fn wrong_unit_is_reported_with_its_path() {
    let r = edited("modal_test", |v| {
        v["content"]["modes"][0]["frequency"]["unit"] = json!("mm")
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("content.modes[0].frequency.unit"), "{e}");
    assert!(
        e.to_string()
            .contains("unit `mm` measures length, expected frequency (for example `Hz`)"),
        "{e}"
    );
}

#[test]
fn uncertainty_must_be_positive_and_present_where_required() {
    let r = edited("modal_test", |v| {
        v["content"]["modes"][0]["frequency"]["uncertainty"]["standard"] = json!(0.0);
        v["content"]["modes"][1]["frequency"]
            .as_object_mut()
            .unwrap()
            .remove("uncertainty");
        v["content"]["mass"]["uncertainty"]["k"] = json!(-1.0);
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(
        e.has("content.modes[0].frequency.uncertainty.standard"),
        "{e}"
    );
    assert!(e.has("content.modes[1].frequency.uncertainty"), "{e}");
    assert!(e.has("content.mass.uncertainty.k"), "{e}");
    assert!(
        e.to_string()
            .contains("standard uncertainty must be positive (got 0)"),
        "{e}"
    );
}

#[test]
fn budget_cannot_exceed_the_combined_uncertainty() {
    let r = edited("deflection_test", |v| {
        v["content"]["points"][0]["displacement"]["uncertainty"]["standard"] = json!(0.001);
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(
        e.has("content.points[0].displacement.uncertainty.standard"),
        "{e}"
    );
    assert!(e.to_string().contains("smaller than its own budget"), "{e}");
}

#[test]
fn modes_must_increase_and_damping_be_a_ratio() {
    let r = edited("modal_test", |v| {
        v["content"]["modes"][1]["frequency"]["value"] = json!(1.0);
        v["content"]["modes"][1]["order"] = json!(1);
        v["content"]["modes"][0]["damping_ratio"]["value"] = json!(1.5);
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("content.modes[1].frequency"), "{e}");
    assert!(e.has("content.modes[1].order"), "{e}");
    assert!(e.has("content.modes[0].damping_ratio.value"), "{e}");
}

#[test]
fn required_fields_and_references() {
    let r = edited("inspection", |v| {
        v.as_object_mut().unwrap().remove("model");
        v["id"] = json!("  ");
        v["content"]["characteristics"][0]["instrument"] = json!("micrometer");
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("id"), "{e}");
    assert!(e.has("model"), "{e}");
    assert!(
        e.to_string()
            .contains("is required for a `inspection` record"),
        "{e}"
    );
    assert!(e.has("content.characteristics[0].target"), "{e}");
    assert!(
        e.to_string()
            .contains("instrument `micrometer` is not listed in `instruments`"),
        "{e}"
    );
}

#[test]
fn recorded_verdict_must_match_the_numbers() {
    let r = edited("inspection", |v| {
        v["content"]["characteristics"][0]["verdict"] = json!("conforming");
        v["content"]["verdict"] = json!("conforming");
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("content.characteristics[0].verdict"), "{e}");
    assert!(e.has("content.verdict"), "{e}");
    assert!(
        e.to_string()
            .contains("recorded conforming but the measurement and limits give nonconforming"),
        "{e}"
    );
}

#[test]
fn inspection_alignment_never_scales() {
    let r = edited("inspection", |v| {
        v["content"]["alignment"]["allow_scale"] = json!(true)
    })
    .unwrap();
    assert!(errors_of(&r).has("content.alignment.allow_scale"));
    let r = edited("scan", |v| {
        v["content"]["alignment"]["transform"][0] = json!(-1.0)
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.to_string().contains("positive determinant"), "{e}");
}

#[test]
fn kit_probe_needs_a_certificate_and_a_valid_calibration() {
    let r = edited("deflection_test", |v| {
        v["instruments"][0]["calibration"]
            .as_object_mut()
            .unwrap()
            .remove("certificate");
        v["created_utc"] = json!("2028-01-05T09:00:00Z");
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("instruments[0].calibration.certificate"), "{e}");
    assert!(e.has("instruments[0].calibration.valid_until"), "{e}");
    assert!(
        e.to_string().contains("calibration expired on 2027-11-20"),
        "{e}"
    );
}

#[test]
fn duplicate_instrument_ids() {
    let r = edited("scan", |v| v["instruments"][1]["id"] = json!("cam")).unwrap();
    let e = errors_of(&r);
    assert!(e.has("instruments[1].id"), "{e}");
    assert!(e.to_string().contains("duplicate id `cam`"), "{e}");
}

#[test]
fn anchors_need_a_model_link() {
    let r = edited("sensor_stream", |v| {
        v.as_object_mut().unwrap().remove("model");
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("content.channels[0].anchor"), "{e}");
}

#[test]
fn conditions_are_physical() {
    let r = edited("modal_test", |v| {
        v["conditions"]["humidity"]["value"] = json!(140);
        v["conditions"]["temperature"] = json!({"value": -300, "unit": "degC"});
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("conditions.humidity.value"), "{e}");
    assert!(e.has("conditions.temperature.value"), "{e}");
}

#[test]
fn series_problems_are_found() {
    let r = edited("sensor_stream", |v| {
        let ch = &mut v["content"]["channels"][0];
        ch["unit"] = json!("N");
        ch["timing"] = json!({"type": "explicit", "times_s": [0.0, 0.1]});
        ch["start_utc"] = json!("yesterday");
        ch["clock"]["sync"]["offset_u_s"] = json!(0.0);
        v["content"]["predictions"][0]["channel"] = json!("ch9");
    })
    .unwrap();
    let e = errors_of(&r);
    for p in [
        "content.channels[0].unit",
        "content.channels[0].timing.times_s",
        "content.channels[0].start_utc",
        "content.channels[0].clock.sync.offset_u_s",
        "content.predictions[0].channel",
    ] {
        assert!(e.has(p), "missing {p} in {e}");
    }
}

#[test]
fn bad_hash_and_timestamp() {
    let r = edited("scan", |v| {
        v["content"]["mesh"]["sha256"] = json!("md5:abc");
        v["created_utc"] = json!("2026-11-27 10:00");
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("content.mesh.sha256"), "{e}");
    assert!(e.has("created_utc"), "{e}");
}

// ------------------------------------------------------------------ consent (P-D9)

#[test]
fn consent_rules() {
    let r = edited("scan", |v| {
        v["consent"].as_object_mut().unwrap().remove("accepted_utc");
        v["consent"]["withheld"] = json!(["/schema", "model", "/content/mesh/uri"]);
    })
    .unwrap();
    let e = errors_of(&r);
    assert!(e.has("consent.accepted_utc"), "{e}");
    assert!(e.has("consent.withheld[0]"), "{e}");
    assert!(e.has("consent.withheld[1]"), "{e}");
    assert!(!e.has("consent.withheld[2]"), "{e}");
}

#[test]
fn shareable_strips_private_fields() {
    let r = example("modal_test");
    let shared = r.shareable().unwrap();
    assert!(shared.get("operator").is_none());
    assert!(shared.get("notes").is_none());
    assert_eq!(shared["kind"], "modal_test");

    let r = example("inspection");
    let shared = r.shareable().unwrap();
    assert!(shared["fabrication"].get("make_item").is_none());
    assert_eq!(shared["fabrication"]["machine"], "Bambu Lab A1");
    let serial = shared["instruments"][1]["serial"].as_str().unwrap();
    assert!(
        serial.starts_with("hash:") && serial.len() == 21,
        "{serial}"
    );
    assert!(!shared.to_string().contains("SY-118204"));

    assert!(
        example("deflection_test").shareable().is_none(),
        "no consent, nothing leaves"
    );
}

#[test]
fn shareable_removes_array_items_in_a_safe_order() {
    let r = edited("sensor_stream", |v| {
        v["consent"]["withheld"] = json!(["/instruments/1", "/instruments/2"])
    })
    .unwrap();
    r.validate().unwrap();
    let shared = r.shareable().unwrap();
    let list = shared["instruments"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], "hub");
}

/// The batch the cloud's Go validator reads (`cloud/internal/measure/envelope_test.go`,
/// `TestAcceptsMeasureCrateBatch`): every example's shareable JSON, plus a local-only record
/// that must stay out. `VIAFORM_WRITE_TESTDATA=1 cargo test` rewrites it; otherwise it must
/// match what this crate emits today.
#[test]
fn cloud_testdata_matches_the_share_batch() {
    let mut records: Vec<MeasureRecord> = KINDS.iter().map(|k| example(k)).collect();
    let mut local = example("scan");
    local.id = "local-only-scan".into();
    local.consent = Consent::local_only("2026-11-27");
    records.push(local);
    records.push(example("scan")); // a repeat: sent once
    let batches = share_batches(&records);
    assert_eq!(batches.len(), 1);
    let sent = batches[0]["records"].as_array().unwrap();
    let shared: Vec<&str> = KINDS
        .into_iter()
        .filter(|k| example(k).consent.shared_model)
        .collect();
    assert!(
        shared.len() >= 4 && shared.len() < KINDS.len(),
        "the examples mix shared and local records"
    );
    assert_eq!(sent.len(), shared.len());
    for (r, kind) in sent.iter().zip(shared) {
        assert_eq!(r["kind"], kind);
        assert!(r.get("operator").is_none() && r.get("notes").is_none());
    }
    assert!(
        share_batches(&[]).is_empty(),
        "the cloud refuses an empty batch"
    );

    let text = serde_json::to_string(&batches[0]).unwrap() + "\n";
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../cloud/testdata/measure-share.json");
    if std::env::var_os("VIAFORM_WRITE_TESTDATA").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &text).unwrap();
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        on_disk,
        text,
        "{} is stale: run VIAFORM_WRITE_TESTDATA=1 cargo test",
        path.display()
    );
}
