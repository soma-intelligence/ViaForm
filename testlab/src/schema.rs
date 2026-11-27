//! JSON Schema (draft 2020-12 subset) for the `test.*` commands: small builders to write the
//! schemas, and a validator for the subset they use, so every command checks its input against
//! the very schema it publishes.
//!
//! Supported keywords: `type` (one or a list), `properties`, `required`, `additionalProperties`
//! (boolean or schema), `items`, `enum`, `const`, `minimum`, `maximum`, `exclusiveMinimum`,
//! `minItems`, `maxItems`, `anyOf`. Unknown keywords (`title`, `description`, `default`...) are
//! ignored, as the standard says.

use serde_json::{Map, Value, json};

/// Every violation, each as `path: message` (`$.modes[0].f_hz: must be > 0`).
pub fn validate(schema: &Value, value: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    check(schema, value, "$", &mut errs);
    errs
}

fn type_ok(t: &str, v: &Value) -> bool {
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

fn check(s: &Value, v: &Value, path: &str, errs: &mut Vec<String>) {
    let Some(s) = s.as_object() else {
        return;
    };
    if let Some(t) = s.get("type") {
        let ok = match t {
            Value::String(t) => type_ok(t, v),
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).any(|t| type_ok(t, v)),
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
    if let Some(c) = s.get("const")
        && c != v
    {
        errs.push(format!("{path}: must be {c}"));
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
        let ok = any.iter().any(|alt| {
            let mut e = Vec::new();
            check(alt, v, path, &mut e);
            e.is_empty()
        });
        if !ok {
            errs.push(format!("{path}: matches none of the allowed forms"));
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

// ---------------------------------------------------------------- builders

/// A number, with a description.
pub fn num(desc: &str) -> Value {
    json!({"type": "number", "description": desc})
}

/// A number strictly above `min`.
pub fn num_gt(min: f64, desc: &str) -> Value {
    json!({"type": "number", "exclusiveMinimum": min, "description": desc})
}

/// A number at or above `min`.
pub fn num_ge(min: f64, desc: &str) -> Value {
    json!({"type": "number", "minimum": min, "description": desc})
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

/// `[x, y, z]`.
pub fn triple(desc: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": desc})
}

/// `[a, b]` numbers.
pub fn pair(desc: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": desc})
}

/// Allow `null` too.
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

/// A closed object: listed properties only.
pub fn object(props: Vec<(&str, Value)>, required: &[&str], desc: &str) -> Value {
    let mut p = Map::new();
    for (k, v) in props {
        p.insert(k.to_string(), v);
    }
    json!({
        "type": "object",
        "description": desc,
        "properties": Value::Object(p),
        "required": required,
        "additionalProperties": false
    })
}

/// An open object: listed properties are checked, others pass.
pub fn open_object(props: Vec<(&str, Value)>, required: &[&str], desc: &str) -> Value {
    let mut o = object(props, required, desc);
    o["additionalProperties"] = json!(true);
    o
}

/// Any JSON object.
pub fn any_object(desc: &str) -> Value {
    json!({"type": "object", "description": desc})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validator_reports_paths() {
        let s = object(
            vec![
                ("a", num_gt(0.0, "")),
                ("b", array(one_of(&["x", "y"], ""), "")),
                ("c", nullable(int_ge(1, ""))),
            ],
            &["a"],
            "",
        );
        assert!(validate(&s, &json!({"a": 1.0, "b": ["x"], "c": null})).is_empty());
        let e = validate(&s, &json!({"a": 0, "b": ["z"], "c": 1.5, "d": 1}));
        assert_eq!(e.len(), 4, "{e:?}");
        assert!(e.iter().any(|m| m == "$.a: must be > 0"));
        assert!(e.iter().any(|m| m.starts_with("$.b[0]: must be one of")));
        assert!(e.iter().any(|m| m == "$: unknown field `d`"));
        assert_eq!(
            validate(&s, &json!({})),
            vec!["$: missing required field `a`"]
        );
    }
}
