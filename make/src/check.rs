//! One check type for every area of the bundle. Errors block the export, warnings and infos never do.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Print,
    Board,
    Bom,
    Drawing,
    Guide,
    Revision,
    Output,
}

/// Where the Fix button goes: a pipeline stage id (`design`, `assemble`, `electronics`, `render`,
/// `make`), or `bom` for the BOM panel and `drawing` for the drawing mode, and the object in it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Target {
    pub stage: String,
    pub object: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Check {
    pub id: String,
    pub area: Area,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub hint: String,
    pub target: Option<Target>,
}

impl Check {
    fn new(severity: Severity, id: &str, area: Area, title: &str, detail: &str, hint: &str) -> Check {
        Check {
            id: id.to_string(),
            area,
            severity,
            title: title.to_string(),
            detail: detail.to_string(),
            hint: hint.to_string(),
            target: None,
        }
    }

    pub fn error(id: &str, area: Area, title: &str, detail: &str, hint: &str) -> Check {
        Check::new(Severity::Error, id, area, title, detail, hint)
    }

    pub fn warning(id: &str, area: Area, title: &str, detail: &str, hint: &str) -> Check {
        Check::new(Severity::Warning, id, area, title, detail, hint)
    }

    pub fn info(id: &str, area: Area, title: &str, detail: &str, hint: &str) -> Check {
        Check::new(Severity::Info, id, area, title, detail, hint)
    }

    /// The same check pointing at a stage and, optionally, an object in it.
    pub fn at(mut self, stage: &str, object: Option<&str>) -> Check {
        self.target = Some(Target { stage: stage.to_string(), object: object.map(str::to_string) });
        self
    }
}

/// Errors first, then warnings, then infos; inside a severity by area, id and title, so the list
/// reads the same on every build.
pub fn sort_checks(c: &mut Vec<Check>) {
    c.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then(a.area.cmp(&b.area))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.title.cmp(&b.title))
    });
}
