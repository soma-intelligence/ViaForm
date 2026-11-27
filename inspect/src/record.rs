//! The `viaform.measure/1` inspection record of a check (`inspect.record`). Built from the
//! check, its profile and the consent, then validated by `viaform-measure` before it leaves.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use viaform_measure::{
    AlignMode, Alignment, Anchor, BlobRef, Conditions, Consent, DeviationSummary, Fabrication, InspectionContent,
    Instrument, InstrumentKind, Material, MeasureRecord, Measured, Measurement, ModelLink, Process, Producer, Unit,
};

use crate::align::AlignMethod;
use crate::session::{Check, InspectError, Res, Session, Source, bad, f, failed, req, s};

/// `sha256:<hex>`.
pub fn sha256_tagged(bytes: &[u8]) -> String {
    let h = Sha256::digest(bytes);
    let mut out = String::from("sha256:");
    for b in h {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// A UUID-shaped id from a hash (stable for the same inputs).
fn uuid_like(seed: &str) -> String {
    let h = Sha256::digest(seed.as_bytes());
    let x: String = h.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-4{}-a{}-{}", &x[0..8], &x[8..12], &x[13..16], &x[17..20], &x[20..32])
}

fn scan_instrument(check: &Check) -> Option<Instrument> {
    let scan = check.scan.as_ref()?;
    let (kind, model, host) = match scan.source {
        Source::PhotoFull | Source::PhotoReduced => (
            InstrumentKind::IphoneCamera,
            Some("Object Capture".to_string()),
            Some(scan.device.clone().unwrap_or_else(|| "iPhone".into())),
        ),
        Source::Lidar => (InstrumentKind::IphoneLidar, None, Some(scan.device.clone().unwrap_or_else(|| "iPhone".into()))),
        Source::Truedepth => (
            InstrumentKind::IphoneTruedepth,
            None,
            Some(scan.device.clone().unwrap_or_else(|| "iPhone".into())),
        ),
        Source::External => (
            InstrumentKind::ExternalImport,
            Some(scan.device.clone().unwrap_or_else(|| "external scanner".into())),
            None,
        ),
    };
    let mut settings = BTreeMap::new();
    settings.insert("source".to_string(), json!(scan.source));
    settings.insert("u_mm".to_string(), json!(scan.u_mm));
    if let Some(sc) = &check.scale {
        settings.insert("scale_method".to_string(), json!(sc.method));
        settings.insert("scale_factor".to_string(), json!(sc.factor));
        settings.insert("scale_u_rel".to_string(), json!(sc.u_rel));
        settings.insert("scale_accepted".to_string(), json!(sc.accepted));
    }
    Some(Instrument {
        id: "scan".into(),
        kind,
        model,
        serial: None,
        firmware: None,
        host,
        resolution: None,
        calibration: None,
        settings,
    })
}

impl Session {
    /// Build (and validate) the record of a check. Writes it to `path` when given.
    pub fn record(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?.to_string();
        let created = s(p, "created_utc").map(str::to_string).unwrap_or_else(|| self.time());
        let check = self.check(&id)?;
        let judgement = check
            .judgement
            .as_ref()
            .ok_or_else(|| bad("judge the check first (inspect.judge): a record carries the verdicts"))?;
        let profile = match &check.profile_id {
            Some(pid) => Some(self.profile(pid)?.clone()),
            None => None,
        };
        let body = check.part.clone();
        // Instruments actually cited.
        let mut cited: Vec<String> = judgement.characteristics.iter().map(|j| j.instrument.clone()).collect();
        if check.align.is_some() {
            cited.push("scan".into());
        }
        cited.sort();
        cited.dedup();
        let mut instruments = Vec::new();
        for iid in &cited {
            if iid == "scan" {
                if let Some(i) = scan_instrument(check) {
                    instruments.push(i);
                }
                continue;
            }
            let info = check
                .instruments
                .get(iid)
                .ok_or_else(|| failed(format!("instrument `{iid}` is cited but unknown")))?;
            let kind: InstrumentKind =
                serde_json::from_value(Value::String(info.kind.clone())).map_err(|_| bad(format!("unknown instrument kind `{}`", info.kind)))?;
            instruments.push(Instrument {
                id: info.id.clone(),
                kind,
                model: info.model.clone(),
                serial: info.serial.clone(),
                firmware: None,
                host: None,
                resolution: info.resolution_mm.map(|r| Measured::exact(r, Unit::Millimetre)),
                calibration: None,
                settings: BTreeMap::new(),
            });
        }
        let characteristics: Vec<viaform_measure::Characteristic> = judgement
            .characteristics
            .iter()
            .map(|j| {
                let state = check.characteristics.iter().find(|c| c.id == j.id);
                viaform_measure::Characteristic {
                    id: j.id.clone(),
                    kind: j.kind,
                    target: Anchor::Face {
                        body: body.clone(),
                        persistent_name: j.face.clone(),
                    },
                    nominal: j.nominal,
                    lower: j.lower,
                    upper: j.upper,
                    measured: state.and_then(|c| c.measured()).unwrap_or_else(|| {
                        Measured::with_u(j.measured, Unit::Millimetre, j.u.max(1e-9), 2.0)
                    }),
                    instrument: j.instrument.clone(),
                    verdict: Some(j.verdict),
                }
            })
            .collect();
        let alignment = check.align.as_ref().map(|a| Alignment {
            mode: match a.method {
                AlignMethod::BestFit => AlignMode::BestFit,
                AlignMethod::Datums => AlignMode::Datums,
            },
            transform: a.matrix,
            rms: Measured::exact(a.rms_mm, Unit::Millimetre),
            datums: a.datums.iter().map(|d| d.name.clone()).collect(),
            allow_scale: false,
        });
        let mut map_ref = None;
        if let (Some(d), Some(path)) = (&check.deviation, s(p, "map_path")) {
            let bytes = crate::deviation::map_bytes(&d.per_vertex);
            std::fs::write(path, &bytes).map_err(|e| failed(format!("cannot write `{path}`: {e}")))?;
            map_ref = Some(BlobRef {
                uri: s(p, "map_uri").unwrap_or(path).to_string(),
                media_type: "application/octet-stream".into(),
                sha256: Some(sha256_tagged(&bytes)),
                bytes: Some(bytes.len() as u64),
            });
        }
        let deviation = check.deviation.as_ref().filter(|d| d.stats.mean_mm.is_finite()).map(|d| DeviationSummary {
            signed_mean: Measured::exact(d.stats.mean_mm, Unit::Millimetre),
            std: Measured::exact(d.stats.std_mm, Unit::Millimetre),
            p95_abs: Measured::exact(d.stats.p95_abs_mm, Unit::Millimetre),
            map: map_ref,
        });
        let content = InspectionContent {
            scan_record: s(p, "scan_record").map(str::to_string),
            alignment,
            deviation,
            decision_rule: judgement.decision_rule,
            characteristics,
            verdict: Some(judgement.verdict),
            accepted_anyway: p.get("accepted_anyway").and_then(Value::as_bool).unwrap_or(false),
        };
        let share = p.get("share").and_then(Value::as_bool).unwrap_or(true);
        let notice = s(p, "notice_version").unwrap_or("2026-11-27");
        let consent = if share {
            Consent::shared(notice, s(p, "accepted_utc").unwrap_or(&created))
        } else {
            Consent::local_only(notice)
        };
        let rid = s(p, "id")
            .map(str::to_string)
            .unwrap_or_else(|| uuid_like(&format!("{}|{}|{}", id, created, check.part)));
        let mut rec = MeasureRecord::new(
            &rid,
            &created,
            Producer {
                app: "viaform".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                engine: Some(format!("viaform-inspect {}", env!("CARGO_PKG_VERSION"))),
            },
            consent,
            Measurement::Inspection(content),
        );
        rec.operator = s(p, "operator").map(str::to_string);
        rec.notes = s(p, "notes").map(str::to_string);
        rec.model = Some(ModelLink {
            project: check.project.clone(),
            revision: check.revision.clone(),
            anchor: Some(Anchor::Body { body: body.clone() }),
        });
        rec.instruments = instruments;
        if let Some(pr) = &profile {
            let mut settings = pr.settings.clone();
            settings.insert("viaform_profile_id".into(), json!(pr.id));
            settings.insert("viaform_profile_version".into(), json!(pr.version));
            if let Some(c) = &pr.compensation {
                settings.insert("compensation_model".into(), json!(c.model));
            }
            rec.fabrication = Some(Fabrication {
                process: Process::Fdm,
                machine: Some(format!("{} {}", pr.machine.vendor, pr.machine.model)),
                material: Some(Material {
                    family: pr.material.family.clone(),
                    brand: pr.material.brand.clone(),
                    product: pr.material.product.clone(),
                    lot: None,
                }),
                make_item: check.make_item.clone(),
                settings,
            });
        } else if let Some(mi) = &check.make_item {
            rec.fabrication = Some(Fabrication {
                process: Process::Fdm,
                machine: None,
                material: None,
                make_item: Some(mi.clone()),
                settings: BTreeMap::new(),
            });
        }
        if let Some(c) = p.get("conditions") {
            rec.conditions = Some(Conditions {
                temperature: f(c, "temperature_c").map(|t| Measured::exact(t, Unit::Celsius)),
                humidity: f(c, "humidity").map(|h| Measured::exact(h, Unit::One)),
                pressure: None,
                source: s(c, "source").map(str::to_string),
            });
        }
        rec.validate().map_err(|e| InspectError {
            code: "invalid_record",
            message: e.to_string(),
        })?;
        let text = rec.to_json();
        if let Some(path) = s(p, "path") {
            std::fs::write(path, &text).map_err(|e| failed(format!("cannot write `{path}`: {e}")))?;
        }
        Ok(json!({
            "id": rec.id,
            "fingerprint": rec.fingerprint(),
            "shared": share,
            "path": s(p, "path"),
            "record": serde_json::from_str::<Value>(&text).map_err(|e| failed(e.to_string()))?,
        }))
    }
}
