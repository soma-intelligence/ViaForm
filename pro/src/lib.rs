//! One entry point for the ViaForm pro commands: every pro crate behind namespaced ids
//! (`<domain>.<verb>`), JSON in and JSON out, for the C bridge (`vf_pro_run`, `vf_pro_schemas`).
//!
//! Replies are `{"ok": value}` or `{"error": {"code", "message"}}`. Codes: `unknown_command`,
//! `bad_params` (the input does not fit the schema), `not_found`, `failed` (the command ran and
//! refused or could not finish), `unsupported`, `panic` (a bug: caught, never crosses the FFI).
//!
//! Stateful crates (inspect, scan, probe, learn, gdt, route, history) keep one state per
//! `session` parameter (default `"default"`) in a process-wide registry; `<domain>.reset`
//! drops it.

use std::panic::{AssertUnwindSafe, catch_unwind};

use serde_json::{Map, Value, json};

mod electronics;
pub mod examples;
mod generative;
mod mechanical;
mod project;
mod real;
mod registry;

/// A command failure.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Error { code, message: message.into() }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Error::new("bad_params", message)
    }
    pub fn failed(message: impl Into<String>) -> Self {
        Error::new("failed", message)
    }
    pub fn unknown(id: &str) -> Self {
        Error::new("unknown_command", format!("unknown command `{id}`"))
    }
}

pub(crate) type Res = Result<Value, Error>;

/// One command as the UI lists it.
pub(crate) struct Cmd {
    pub id: String,
    pub domain: &'static str,
    pub summary: String,
    pub input: Value,
    pub output: Value,
    /// Parameters that run as they are, when known.
    pub example: Option<Value>,
}

impl Cmd {
    pub fn new(id: impl Into<String>, domain: &'static str, summary: impl Into<String>, input: Value, output: Value) -> Self {
        Cmd { id: id.into(), domain, summary: summary.into(), input, output, example: None }
    }
    pub fn example(mut self, e: Value) -> Self {
        self.example = Some(e);
        self
    }
    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        m.insert("domain".into(), json!(self.domain));
        m.insert("summary".into(), json!(self.summary));
        m.insert("input".into(), self.input.clone());
        m.insert("output".into(), self.output.clone());
        if let Some(e) = &self.example {
            m.insert("example".into(), e.clone());
        }
        Value::Object(m)
    }
}

/// Runs one command: `{"ok": value}` or `{"error": {"code", "message"}}`. Never panics.
pub fn run(id: &str, params: &Value) -> Value {
    let params = if params.is_null() { Value::Object(Map::new()) } else { params.clone() };
    guarded(id, || dispatch(id, &params))
}

/// Runs `f` and shapes its reply; a panic becomes the error code `panic`.
fn guarded(id: &str, f: impl FnOnce() -> Res) -> Value {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"error": {"code": e.code, "message": e.message}}),
        Err(p) => {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".into());
            json!({"error": {"code": "panic", "message": format!("{id}: {msg}")}})
        }
    }
}

fn dispatch(id: &str, params: &Value) -> Res {
    if !params.is_object() {
        return Err(Error::bad("parameters must be a JSON object"));
    }
    let domain = id.split('.').next().unwrap_or_default();
    match domain {
        "measure" | "test" | "inspect" | "scan" | "probe" => real::run(domain, id, params),
        "smooth" | "surrogate" | "learn" => generative::run(domain, id, params),
        "gdt" | "cam" | "fatigue" => mechanical::run(domain, id, params),
        "ecad" | "sipi" | "spice" | "route" | "system" => electronics::run(domain, id, params),
        "history" => project::run(id, params),
        _ => Err(Error::unknown(id)),
    }
}

pub(crate) fn all_commands() -> Vec<Cmd> {
    let mut v = Vec::new();
    v.extend(real::commands());
    v.extend(generative::commands());
    v.extend(mechanical::commands());
    v.extend(electronics::commands());
    v.extend(project::commands());
    let ex = examples::published();
    for c in &mut v {
        if let Some(e) = ex.get(c.id.as_str()) {
            c.example = Some(e.clone());
        }
    }
    v
}

/// Every command with its schema: `{"commands": [{id, domain, summary, input, output, example?}]}`.
pub fn schemas() -> Value {
    let list: Vec<Value> = catch_unwind(|| all_commands().iter().map(Cmd::to_json).collect()).unwrap_or_default();
    json!({"commands": list})
}

// ---------------------------------------------------------------- shared helpers

/// The `session` parameter (default `"default"`).
pub(crate) fn session_of(p: &Value) -> String {
    p.get("session").and_then(Value::as_str).unwrap_or("default").to_string()
}

/// The parameters without `session` (crate schemas refuse unknown fields).
pub(crate) fn strip_session(p: &Value) -> Value {
    let mut p = p.clone();
    if let Some(o) = p.as_object_mut() {
        o.remove("session");
    }
    p
}

/// A string parameter that must be there.
pub(crate) fn req_str<'a>(p: &'a Value, key: &str) -> Result<&'a str, Error> {
    p.get(key).and_then(Value::as_str).ok_or_else(|| Error::bad(format!("`{key}` (string) is required")))
}

pub(crate) fn opt_str<'a>(p: &'a Value, key: &str) -> Option<&'a str> {
    p.get(key).and_then(Value::as_str)
}

/// Deserialises a value, a failure being `bad_params`.
pub(crate) fn typed<T: serde::de::DeserializeOwned>(v: &Value, what: &str) -> Result<T, Error> {
    serde_json::from_value(v.clone()).map_err(|e| Error::bad(format!("{what}: {e}")))
}

pub(crate) fn to_value<T: serde::Serialize>(v: &T) -> Res {
    serde_json::to_value(v).map_err(|e| Error::failed(e.to_string()))
}

/// Maps an inner crate's error string: `bad parameters...` is `bad_params`, the rest `failed`.
pub(crate) fn string_err(m: String) -> Error {
    let l = m.to_ascii_lowercase();
    if l.starts_with("bad parameters") || l.starts_with("invalid parameters") {
        Error::bad(m)
    } else if l.starts_with("unknown command") {
        Error::new("unknown_command", m)
    } else {
        Error::failed(m)
    }
}

/// Error for a crate whose failures carry schema details: details present means `bad_params`.
pub(crate) fn detail_err(message: String, details: &[String]) -> Error {
    if details.is_empty() {
        string_err(message)
    } else {
        Error::bad(format!("{message}: {}", details.join("; ")))
    }
}

/// Small JSON Schema builders for the wrapper commands.
pub(crate) mod sch {
    use serde_json::{Map, Value, json};

    pub fn obj(props: &[(&str, Value)], required: &[&str]) -> Value {
        let mut m = Map::new();
        for (k, v) in props {
            m.insert((*k).to_string(), v.clone());
        }
        json!({"type": "object", "properties": m, "required": required})
    }
    pub fn s(desc: &str) -> Value {
        json!({"type": "string", "description": desc})
    }
    pub fn n(desc: &str) -> Value {
        json!({"type": "number", "description": desc})
    }
    pub fn i(desc: &str) -> Value {
        json!({"type": "integer", "minimum": 0, "description": desc})
    }
    pub fn b(desc: &str) -> Value {
        json!({"type": "boolean", "description": desc})
    }
    pub fn o(desc: &str) -> Value {
        json!({"type": "object", "description": desc})
    }
    pub fn a(items: Value, desc: &str) -> Value {
        json!({"type": "array", "items": items, "description": desc})
    }
    pub fn e(options: &[&str], desc: &str) -> Value {
        json!({"type": "string", "enum": options, "description": desc})
    }
    pub fn session() -> (&'static str, Value) {
        ("session", s("State key (default \"default\")"))
    }
    pub fn out(desc: &str) -> Value {
        json!({"type": "object", "description": desc})
    }
    /// `{session}` plus the given properties.
    pub fn sess(props: &[(&str, Value)], required: &[&str]) -> Value {
        let mut p: Vec<(&str, Value)> = vec![session()];
        p.extend(props.iter().cloned());
        obj(&p, required)
    }
    /// Adds the `session` property to a crate schema.
    pub fn with_session(mut schema: Value) -> Value {
        if let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut) {
            props.insert("session".into(), s("State key (default \"default\")"));
        } else if schema.is_object() {
            schema["properties"] = json!({"session": s("State key (default \"default\")")});
        }
        schema
    }
    pub fn reset() -> Value {
        sess(&[("all", b("Drop every session of this domain"))], &[])
    }
}

/// `<domain>.reset` for a registry.
pub(crate) fn reset<T: Send + 'static>(reg: &'static registry::Registry<T>, p: &Value) -> Res {
    if p.get("all").and_then(Value::as_bool) == Some(true) {
        let n = reg.clear();
        return Ok(json!({"dropped": n}));
    }
    let s = session_of(p);
    Ok(json!({"dropped": usize::from(reg.remove(&s)), "session": s}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_an_error() {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let r = guarded("x.y", || panic!("boom"));
        std::panic::set_hook(prev);
        assert_eq!(r["error"]["code"], "panic");
        assert!(r["error"]["message"].as_str().unwrap().contains("boom"));
        assert_eq!(guarded("x.y", || Ok(json!(1))), json!({"ok": 1}));
    }
}
