//! Revision consistency: every input of the manufacturing bundle must be current in the
//! pipeline, and present in the saved file when the pipeline says it exists.

use serde_json::Value;
use viaform_core::flow::Status;

use crate::board::has_board;
use crate::check::{Area, Check};
use crate::manifest::SourceRev;
use crate::source::Source;

/// The bundle artifact in the pipeline.
pub const BUNDLE: &str = "make.bundle";

/// Inputs A5 does not package (Train is out of scope).
const SKIPPED: &[&str] = &["train.policy"];

fn fingerprint(doc: &Value, id: &str, n: u64) -> Option<String> {
    doc["nodes"][id]["revisions"].as_array()?.iter().find(|r| r["number"].as_u64() == Some(n))?["fingerprint"].as_str().map(str::to_string)
}

/// The source revisions for the manifest and the checks on them.
pub fn check_revisions(src: &Source) -> (Vec<SourceRev>, Vec<Check>) {
    let Some(flow) = &src.flow else {
        return (
            Vec::new(),
            vec![Check::info(
                "rev.no_pipeline",
                Area::Revision,
                "No pipeline",
                "The project was saved without a pipeline, so the bundle records no source revisions",
                "Open the project in ViaForm and save it to record the pipeline",
            )],
        );
    };
    let doc = viaform_core::flow::persist::to_doc(flow);
    let inputs: Vec<String> = flow.graph().artifact(BUNDLE).map(|a| a.inputs.clone()).unwrap_or_default();
    let mut sources = Vec::new();
    let mut checks = Vec::new();
    for id in inputs.iter().filter(|i| !SKIPPED.contains(&i.as_str())) {
        let Some(def) = flow.graph().artifact(id) else { continue };
        let n = flow.revision(id);
        let status = flow.status(id);
        let name = (n > 0).then(|| flow.revision_name(id, n));
        sources.push(SourceRev {
            artifact: id.clone(),
            revision: n,
            revision_name: name.clone(),
            status: status.name().to_string(),
            fingerprint: if n > 0 { fingerprint(&doc, id, n) } else { None },
        });
        let shown = name.clone().unwrap_or_else(|| def.name.clone());
        let action = flow.action(id)["label"].as_str().unwrap_or("").to_string();
        let stage = def.stage.as_str();
        match status {
            Status::Stale => checks.push(
                Check::error(
                    "rev.stale",
                    Area::Revision,
                    &format!("{shown} is out of date"),
                    &flow.reason(id),
                    if action.is_empty() { "Update it in the pipeline" } else { &action },
                )
                .at(stage, Some(id)),
            ),
            Status::Failed => checks.push(
                Check::error(
                    "rev.failed",
                    Area::Revision,
                    &format!("{} failed", def.name),
                    &flow.reason(id),
                    &format!("{} {} in {}", if action.is_empty() { "Retry" } else { &action }, def.name, stage),
                )
                .at(stage, Some(id)),
            ),
            Status::Running => checks.push(
                Check::error(
                    "rev.running",
                    Area::Revision,
                    &format!("{} is being built", def.name),
                    &flow.reason(id),
                    &format!("Wait for {} to finish, or stop it", def.name),
                )
                .at(stage, Some(id)),
            ),
            Status::Empty => checks.push(
                Check::info("rev.empty", Area::Revision, &format!("{} is not built", def.name), "Not built yet", &format!("Build {} to include it", def.name))
                    .at(stage, Some(id)),
            ),
            Status::Current => {}
        }
        if n > 0 {
            let missing = match id.as_str() {
                "assemble.assembly" if src.assembly.is_none() => Some("assembly"),
                "electronics.board" if !has_board(src) => Some("board"),
                _ => None,
            };
            if let Some(what) = missing {
                checks.push(
                    Check::error(
                        "rev.missing_entry",
                        Area::Revision,
                        &format!("The saved file has no {what}"),
                        &format!("The saved file has no {what}, although {shown} exists"),
                        "Save the project again, then build",
                    )
                    .at(stage, Some(id)),
                );
            }
        }
    }
    (sources, checks)
}
