//! JSON Schema (draft 2020-12 subset) builders and a validator for that subset, so each
//! command checks its input against the schema it publishes.
//!
//! Keywords checked: `type` (one or a list), `properties`, `required`, `additionalProperties`
//! (boolean or schema), `items`, `enum`, `minimum`, `exclusiveMinimum`, `maximum`, `minItems`,
//! `oneOf`/`anyOf` (at least one branch must pass), `$ref` to `#/$defs/...` of the root.
//! Other keywords (`title`, `description`, `default`) are annotations.

use serde_json::{Value, json};

/// Every violation as `path: message`.
pub fn validate(schema: &Value, value: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    check(schema, schema, value, "$", &mut errs);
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

fn check(root: &Value, s: &Value, v: &Value, path: &str, errs: &mut Vec<String>) {
    let Some(s) = s.as_object() else { return };
    if let Some(r) = s.get("$ref").and_then(Value::as_str) {
        let target = r
            .strip_prefix("#/$defs/")
            .and_then(|n| root.get("$defs").and_then(|d| d.get(n)));
        match target {
            Some(t) => check(root, t, v, path, errs),
            None => errs.push(format!("{path}: unresolved schema reference {r}")),
        }
        return;
    }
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
    for key in ["oneOf", "anyOf"] {
        if let Some(alts) = s.get(key).and_then(Value::as_array) {
            let mut best: Option<Vec<String>> = None;
            let mut ok = false;
            for alt in alts {
                let mut e = Vec::new();
                check(root, alt, v, path, &mut e);
                if e.is_empty() {
                    ok = true;
                    break;
                }
                if best.as_ref().is_none_or(|b| e.len() < b.len()) {
                    best = Some(e);
                }
            }
            if !ok {
                errs.push(format!("{path}: matches none of the allowed forms"));
                errs.extend(best.unwrap_or_default());
            }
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
                Some(ps) => check(root, ps, val, &sub, errs),
                None => match s.get("additionalProperties") {
                    Some(Value::Bool(false)) => errs.push(format!("{path}: unknown field `{k}`")),
                    Some(extra @ Value::Object(_)) => check(root, extra, val, &sub, errs),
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
        if let Some(items) = s.get("items") {
            for (i, it) in arr.iter().enumerate() {
                check(root, items, it, &format!("{path}[{i}]"), errs);
            }
        }
    }
}

// ---------------------------------------------------------------- builders

pub fn num(desc: &str) -> Value {
    json!({"type": "number", "description": desc})
}
pub fn pos(desc: &str) -> Value {
    json!({"type": "number", "exclusiveMinimum": 0, "description": desc})
}
pub fn nonneg(desc: &str) -> Value {
    json!({"type": "number", "minimum": 0, "description": desc})
}
pub fn string(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}
pub fn boolean(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}
pub fn enumer(values: &[&str], desc: &str) -> Value {
    json!({"type": "string", "enum": values, "description": desc})
}
pub fn array(items: Value, desc: &str) -> Value {
    json!({"type": "array", "items": items, "description": desc})
}
pub fn reference(name: &str) -> Value {
    json!({"$ref": format!("#/$defs/{name}")})
}

/// A closed object: `props` as (name, schema), `required` names.
pub fn object(props: &[(&str, Value)], required: &[&str], desc: &str) -> Value {
    let mut p = serde_json::Map::new();
    for (k, v) in props {
        p.insert((*k).to_string(), v.clone());
    }
    json!({"type": "object", "properties": p, "required": required, "additionalProperties": false, "description": desc})
}
