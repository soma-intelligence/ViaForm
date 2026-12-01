//! The inspection report (`inspect.report`): JSON for the apps and the record, CSV for a
//! spreadsheet. The signed PDF report comes later (paid offer, design question 1).

use serde_json::{Value, json};

use crate::session::{Res, Session, bad, failed, req, s, unsupported};

impl Session {
    pub fn report(&mut self, p: &Value) -> Res<Value> {
        let id = req(p, "check_id")?;
        let format = s(p, "format").unwrap_or("json");
        let created = self.time();
        let check = self.check(id)?;
        let mut warnings: Vec<String> = Vec::new();
        if let Some(sc) = &check.scale {
            warnings.extend(sc.problems.iter().cloned());
        } else if check.scan.is_some() {
            warnings.push("no scale reference was solved: a photo scan's scale is unknown".into());
        }
        if let Some(a) = &check.align
            && !a.converged
        {
            warnings.push("the alignment did not converge within the iteration limit".into());
        }
        let report = json!({
            "schema": "viaform.inspect.report/1",
            "check_id": check.id,
            "created_utc": created,
            "part": {"name": check.part, "project": check.project, "revision": check.revision,
                     "make_item": check.make_item, "profile_id": check.profile_id,
                     "vertices": check.model.vertices.len()},
            "capture": check.scan.as_ref().map(|sc| json!({
                "source": sc.source, "path": sc.path, "points": sc.points.len(),
                "faces": sc.triangles.len(), "u_mm": sc.u_mm, "device": sc.device,
            })),
            "scale": check.scale,
            "alignment": check.align,
            "deviation": check.deviation,
            "features": check.fits,
            "judgement": check.judgement,
            "verdict": check.judgement.as_ref().map(|j| j.verdict),
            "warnings": warnings,
        });
        let text = match format {
            "json" => serde_json::to_string_pretty(&report).map_err(|e| failed(e.to_string()))? + "\n",
            "csv" => {
                let j = check
                    .judgement
                    .as_ref()
                    .ok_or_else(|| bad("judge the check first (inspect.judge): the CSV lists the verdicts"))?;
                let mut out = String::from("id,kind,face,nominal_mm,lower_mm,upper_mm,measured_mm,u_mm,expanded_mm,instrument,verdict\n");
                for c in &j.characteristics {
                    out.push_str(&format!(
                        "{},{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{},{}\n",
                        c.id,
                        serde_json::to_value(c.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                        c.face,
                        c.nominal,
                        c.lower,
                        c.upper,
                        c.measured,
                        c.u,
                        c.expanded,
                        c.instrument,
                        serde_json::to_value(c.verdict).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                    ));
                }
                out
            }
            "pdf" => return Err(unsupported("the PDF report comes later; ask for json or csv")),
            f => return Err(bad(format!("unknown format `{f}`"))),
        };
        if let Some(path) = s(p, "path") {
            std::fs::write(path, &text).map_err(|e| failed(format!("cannot write `{path}`: {e}")))?;
        }
        Ok(match format {
            "json" => json!({"path": s(p, "path"), "format": "json", "report": report}),
            _ => json!({"path": s(p, "path"), "format": "csv", "text": text}),
        })
    }
}
