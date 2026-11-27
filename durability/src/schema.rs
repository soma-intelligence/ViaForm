//! JSON Schema (draft 2020-12 subset): builders for the command schemas and a validator for
//! the keywords they use, so each command checks its input against the schema it publishes.
//!
//! Keywords: `type` (one or a list), `properties`, `required`, `additionalProperties`
//! (boolean or schema), `items`, `enum`, `minimum`, `maximum`, `exclusiveMinimum`,
//! `minItems`, `maxItems`, `anyOf`. Others (`description`, `default`...) are ignored.

use serde_json::{Map, Value, json};

/// Every violation as `path: message`.
pub fn validate(schema: &Value, value: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    check(schema, value, "$", &mut errs);
    errs
}

fn is_type(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        "integer" => v.as_f64().is_some_and(|x| x.fract() == 0.0),
        _ => true,
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn check(s: &Value, v: &Value, path: &str, errs: &mut Vec<String>) {
    let Some(s) = s.as_object() else { return };
    if let Some(t) = s.get("type") {
        let ok = match t {
            Value::String(t) => is_type(t, v),
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).any(|t| is_type(t, v)),
            _ => true,
        };
        if !ok {
            errs.push(format!("{path}: expected {t}, got {}", kind(v)));
            return;
        }
    }
    if let Some(e) = s.get("enum").and_then(Value::as_array)
        && !e.contains(v)
    {
        let opts: Vec<String> = e.iter().map(Value::to_string).collect();
        errs.push(format!("{path}: must be one of {}", opts.join(", ")));
    }
    if let Some(x) = v.as_f64() {
        if let Some(m) = s.get("minimum").and_then(Value::as_f64)
            && x < m
        {
            errs.push(format!("{path}: must be >= {m}"));
        }
        if let Some(m) = s.get("exclusiveMinimum").and_then(Value::as_f64)
            && x <= m
        {
            errs.push(format!("{path}: must be > {m}"));
        }
        if let Some(m) = s.get("maximum").and_then(Value::as_f64)
            && x > m
        {
            errs.push(format!("{path}: must be <= {m}"));
        }
    }
    if let Some(any) = s.get("anyOf").and_then(Value::as_array) {
        let mut best: Option<Vec<String>> = None;
        for alt in any {
            let mut e = Vec::new();
            check(alt, v, path, &mut e);
            if e.is_empty() {
                best = None;
                break;
            }
            if best.as_ref().is_none_or(|b| e.len() < b.len()) {
                best = Some(e);
            }
        }
        if let Some(b) = best {
            errs.push(format!("{path}: matches none of the allowed forms (closest: {})", b.join("; ")));
        }
    }
    if let Some(obj) = v.as_object() {
        let props = s.get("properties").and_then(Value::as_object);
        if let Some(req) = s.get("required").and_then(Value::as_array) {
            for r in req.iter().filter_map(Value::as_str) {
                if !obj.contains_key(r) {
                    errs.push(format!("{path}: missing required field `{r}`"));
                }
            }
        }
        for (k, val) in obj {
            let sub = format!("{path}.{k}");
            match props.and_then(|p| p.get(k)) {
                Some(ps) => check(ps, val, &sub, errs),
                None => match s.get("additionalProperties") {
                    Some(Value::Bool(false)) => errs.push(format!("{path}: unknown field `{k}`")),
                    Some(extra @ Value::Object(_)) => check(extra, val, &sub, errs),
                    _ => {}
                },
            }
        }
    }
    if let Some(arr) = v.as_array() {
        if let Some(m) = s.get("minItems").and_then(Value::as_u64)
            && (arr.len() as u64) < m
        {
            errs.push(format!("{path}: needs at least {m} item(s)"));
        }
        if let Some(m) = s.get("maxItems").and_then(Value::as_u64)
            && (arr.len() as u64) > m
        {
            errs.push(format!("{path}: allows at most {m} item(s)"));
        }
        if let Some(items) = s.get("items") {
            for (i, it) in arr.iter().enumerate() {
                check(items, it, &format!("{path}[{i}]"), errs);
            }
        }
    }
}

// MARK: Builders

pub fn num(desc: &str) -> Value {
    json!({"type": "number", "description": desc})
}
pub fn num_gt(min: f64, desc: &str) -> Value {
    json!({"type": "number", "exclusiveMinimum": min, "description": desc})
}
pub fn num_ge(min: f64, desc: &str) -> Value {
    json!({"type": "number", "minimum": min, "description": desc})
}
pub fn num_range(min: f64, max: f64, desc: &str) -> Value {
    json!({"type": "number", "minimum": min, "maximum": max, "description": desc})
}
pub fn int_ge(min: i64, desc: &str) -> Value {
    json!({"type": "integer", "minimum": min, "description": desc})
}
pub fn string(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}
pub fn boolean(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}
pub fn one_of(options: &[&str], desc: &str) -> Value {
    json!({"type": "string", "enum": options, "description": desc})
}
pub fn array(items: Value, desc: &str) -> Value {
    json!({"type": "array", "items": items, "description": desc})
}
/// Fixed-length number array.
pub fn numbers(n: usize, desc: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": n, "maxItems": n, "description": desc})
}
pub fn any_of(alts: Vec<Value>, desc: &str) -> Value {
    json!({"anyOf": alts, "description": desc})
}
pub fn nullable(mut s: Value) -> Value {
    if let Some(t) = s.get("type").cloned() {
        let mut types = match t {
            Value::Array(a) => a,
            other => vec![other],
        };
        types.push(json!("null"));
        s["type"] = Value::Array(types);
    }
    s
}
/// A closed object.
pub fn object(props: Vec<(&str, Value)>, required: &[&str], desc: &str) -> Value {
    let mut p = Map::new();
    for (k, v) in props {
        p.insert(k.to_string(), v);
    }
    json!({"type": "object", "properties": p, "required": required, "additionalProperties": false, "description": desc})
}
/// An object that leaves extra fields alone (outputs).
pub fn open_object(desc: &str) -> Value {
    json!({"type": "object", "description": desc})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_paths() {
        let s = object(vec![("a", num_gt(0.0, "a")), ("b", array(numbers(2, "p"), "list"))], &["a"], "x");
        assert!(validate(&s, &json!({"a": 1.0, "b": [[1, 2]]})).is_empty());
        let e = validate(&s, &json!({"a": 0.0, "b": [[1]], "c": 1}));
        assert_eq!(e.len(), 3, "{e:?}");
        assert!(e.iter().any(|m| m.starts_with("$.b[0]")));
    }
}
