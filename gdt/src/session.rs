//! A session holds one MBD model and the stack-ups, and runs the commands.

use std::collections::BTreeMap;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::commands::commands;
use crate::evaluate::{self, EvalInput};
use crate::model::{DatumFeature, Dimension, FeatureControlFrame, MbdModel, Standard, Target};
use crate::stackup::{self, AnalysisOptions, Contributor, Stackup};
use crate::{iso286, schema, validate};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GdtError {
    /// `bad_params`, `not_found`, `invalid`, `unsupported`, `failed`.
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for GdtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for GdtError {}

pub type Res<T> = Result<T, GdtError>;

fn bad(m: impl Into<String>) -> GdtError {
    GdtError {
        code: "bad_params",
        message: m.into(),
    }
}
fn not_found(m: impl Into<String>) -> GdtError {
    GdtError {
        code: "not_found",
        message: m.into(),
    }
}
fn invalid(m: impl Into<String>) -> GdtError {
    GdtError {
        code: "invalid",
        message: m.into(),
    }
}

fn typed<T: DeserializeOwned>(v: &Value, what: &str) -> Res<T> {
    serde_json::from_value(v.clone()).map_err(|e| bad(format!("{what}: {e}")))
}

fn to_json<T: Serialize>(v: &T) -> Res<Value> {
    serde_json::to_value(v).map_err(|e| GdtError {
        code: "failed",
        message: e.to_string(),
    })
}

#[derive(Debug, Clone)]
pub struct Session {
    pub model: MbdModel,
    pub stackups: BTreeMap<String, Stackup>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Session {
            model: MbdModel::new("part", Standard::AsmeY14_5_2018),
            stackups: BTreeMap::new(),
        }
    }

    /// Run a command after checking its parameters against the schema.
    pub fn call(&mut self, cmd: &str, params: &Value) -> Res<Value> {
        let spec = commands()
            .into_iter()
            .find(|c| c.id == cmd)
            .ok_or_else(|| not_found(format!("unknown command `{cmd}`: see commands()")))?;
        let problems = schema::check(&spec.params, params);
        if !problems.is_empty() {
            return Err(bad(problems.join("; ")));
        }
        let p = params;
        match cmd {
            "gdt.iso286.limits" => {
                let l = iso286::limits(num(p, "nominal_mm"), &st(p, "class")).map_err(|e| bad(e.0))?;
                to_json(&l)
            }
            "gdt.iso286.fit" => {
                let f = iso286::fit(num(p, "nominal_mm"), &st(p, "fit")).map_err(|e| bad(e.0))?;
                to_json(&f)
            }
            "gdt.model.new" => {
                let standard: Standard = typed(&p["standard"], "standard")?;
                let name = p.get("name").and_then(Value::as_str).unwrap_or("part");
                self.model = MbdModel::new(name, standard);
                to_json(&self.model)
            }
            "gdt.model.load" => {
                let m: MbdModel = typed(&p["model"], "model")?;
                if m.schema != crate::model::MODEL_SCHEMA {
                    return Err(bad(format!("model schema `{}` is not {}", m.schema, crate::model::MODEL_SCHEMA)));
                }
                if m.unit != "mm" {
                    return Err(bad("model unit must be mm"));
                }
                self.model = m;
                to_json(&validate::validate(&self.model))
            }
            "gdt.model.get" => to_json(&self.model),
            "gdt.datum.add" => {
                let label = st(p, "label");
                if self.model.datum(&label).is_some() {
                    return Err(invalid(format!("datum {label} already exists")));
                }
                let target: Target = typed(&p["target"], "target")?;
                self.model.datums.push(DatumFeature { label, target });
                to_json(&validate::validate(&self.model))
            }
            "gdt.dimension.add" => {
                let d: Dimension = typed(p, "dimension")?;
                self.ensure_free_id(&d.id)?;
                let rep = validate::validate_dimension(self.model.standard, &d);
                let limits = d.limits().ok().flatten();
                self.model.dimensions.push(d);
                Ok(json!({"limits_mm": limits, "report": to_json(&rep)?}))
            }
            "gdt.frame.add" => {
                let f: FeatureControlFrame = typed(&p["frame"], "frame")?;
                self.ensure_free_id(&f.id)?;
                let rep = validate::validate_frame(&self.model, &f);
                self.model.frames.push(f);
                to_json(&rep)
            }
            "gdt.remove" => {
                let id = st(p, "id");
                let before = self.model.dimensions.len() + self.model.frames.len() + self.model.datums.len();
                self.model.dimensions.retain(|d| d.id != id);
                self.model.frames.retain(|f| f.id != id);
                self.model.datums.retain(|d| d.label != id);
                let after = self.model.dimensions.len() + self.model.frames.len() + self.model.datums.len();
                if before == after {
                    return Err(not_found(format!("nothing named `{id}` on the model")));
                }
                to_json(&validate::validate(&self.model))
            }
            "gdt.validate" => to_json(&validate::validate(&self.model)),
            "gdt.evaluate" => {
                let input: EvalInput = typed(p, "evaluate")?;
                if self.model.frame(&input.frame_id).is_none() {
                    return Err(not_found(format!("frame `{}` is not on the model", input.frame_id)));
                }
                let e = evaluate::evaluate(&self.model, &input).map_err(|m| {
                    if m.contains("not built in yet") {
                        GdtError {
                            code: "unsupported",
                            message: m,
                        }
                    } else {
                        invalid(m)
                    }
                })?;
                to_json(&e)
            }
            "stackup.new" => {
                let s: Stackup = typed(p, "stackup")?;
                if self.stackups.contains_key(&s.id) {
                    return Err(invalid(format!("stack-up `{}` already exists", s.id)));
                }
                if let (Some(l), Some(u)) = (s.lsl_mm, s.usl_mm)
                    && l >= u
                {
                    return Err(bad(format!("lsl_mm {l} must be below usl_mm {u}")));
                }
                let out = to_json(&s)?;
                self.stackups.insert(s.id.clone(), s);
                Ok(out)
            }
            "stackup.contributor.add" => {
                let id = st(p, "stackup_id");
                let c: Contributor = typed(&p["contributor"], "contributor")?;
                let s = self.stackups.get_mut(&id).ok_or_else(|| not_found(format!("stack-up `{id}` does not exist")))?;
                if s.contributors.iter().any(|x| x.id == c.id) {
                    return Err(invalid(format!("contributor `{}` already in `{id}`", c.id)));
                }
                let r = c.resolved().map_err(bad)?;
                let sens = stackup::sensitivity(&s.closure, &r.variable).map_err(bad)?;
                s.contributors.push(c);
                Ok(json!({"id": r.id, "upper": r.upper, "lower": r.lower, "sensitivity": sens}))
            }
            "stackup.analyze" => {
                let id = st(p, "stackup_id");
                let s = self.stackups.get(&id).ok_or_else(|| not_found(format!("stack-up `{id}` does not exist")))?;
                let mut o = p.clone();
                if let Some(m) = o.as_object_mut() {
                    m.remove("stackup_id");
                }
                let opt: AnalysisOptions = typed(&o, "options")?;
                let a = stackup::analyze(s, &opt).map_err(invalid)?;
                to_json(&a)
            }
            "stackup.get" => {
                let id = st(p, "stackup_id");
                let s = self.stackups.get(&id).ok_or_else(|| not_found(format!("stack-up `{id}` does not exist")))?;
                to_json(s)
            }
            _ => Err(GdtError {
                code: "unsupported",
                message: format!("command `{cmd}` has a schema but no handler"),
            }),
        }
    }

    fn ensure_free_id(&self, id: &str) -> Res<()> {
        if self.model.dimension(id).is_some() || self.model.frame(id).is_some() {
            return Err(invalid(format!("id `{id}` is already used on the model")));
        }
        Ok(())
    }
}

fn num(p: &Value, k: &str) -> f64 {
    p.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN)
}
fn st(p: &Value, k: &str) -> String {
    p.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}
