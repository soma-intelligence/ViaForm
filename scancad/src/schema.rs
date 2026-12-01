//! A small JSON Schema checker for command inputs. It covers the subset the `scan.*` schemas use:
//! `type` (string or list), `const`, `properties`, `required`, `additionalProperties: false`, `enum`,
//! `items`, `minItems`, `maxItems`, `minimum`, `exclusiveMinimum`, `maximum` and `oneOf`.

use serde_json::Value;

/// Check `v` against `schema`; every problem comes back with its JSON path.
pub fn check(schema: &Value, v: &Value) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    walk(schema, v, "$", &mut errs);
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

fn type_ok(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "number" => v.is_number(),
        "integer" => v.as_i64().is_some() || v.as_u64().is_some(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => true,
    }
}

fn walk(s: &Value, v: &Value, path: &str, errs: &mut Vec<String>) {
    if let Some(alts) = s.get("oneOf").and_then(Value::as_array) {
        let ok = alts.iter().filter(|a| check(a, v).is_ok()).count();
        if ok != 1 {
            errs.push(format!("{path}: matches {ok} of the {} allowed forms, expected exactly one", alts.len()));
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
            errs.push(format!("{path}: expected {t}, found {}", kind(v)));
            return;
        }
    }
    if let Some(c) = s.get("const")
        && c != v
    {
        errs.push(format!("{path}: expected {c}, found {v}"));
    }
    if let Some(e) = s.get("enum").and_then(Value::as_array)
        && !e.contains(v)
    {
        errs.push(format!("{path}: {v} is not one of {}", Value::Array(e.clone())));
    }
    if let Some(x) = v.as_f64() {
        if let Some(m) = s.get("minimum").and_then(Value::as_f64)
            && x < m
        {
            errs.push(format!("{path}: {x} is below {m}"));
        }
        if let Some(m) = s.get("exclusiveMinimum").and_then(Value::as_f64)
            && x <= m
        {
            errs.push(format!("{path}: {x} must be above {m}"));
        }
        if let Some(m) = s.get("maximum").and_then(Value::as_f64)
            && x > m
        {
            errs.push(format!("{path}: {x} is above {m}"));
        }
    }
    if let Some(arr) = v.as_array() {
        if let Some(n) = s.get("minItems").and_then(Value::as_u64)
            && (arr.len() as u64) < n
        {
            errs.push(format!("{path}: needs at least {n} items"));
        }
        if let Some(n) = s.get("maxItems").and_then(Value::as_u64)
            && (arr.len() as u64) > n
        {
            errs.push(format!("{path}: takes at most {n} items"));
        }
        if let Some(items) = s.get("items") {
            for (i, it) in arr.iter().enumerate() {
                walk(items, it, &format!("{path}[{i}]"), errs);
            }
        }
    }
    if let Some(obj) = v.as_object() {
        let props = s.get("properties").and_then(Value::as_object);
        for r in s.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !obj.contains_key(r) {
                errs.push(format!("{path}: missing `{r}`"));
            }
        }
        for (k, val) in obj {
            match props.and_then(|p| p.get(k)) {
                Some(ps) => walk(ps, val, &format!("{path}.{k}"), errs),
                None if s.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    errs.push(format!("{path}: unknown field `{k}`"))
                }
                None => {}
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reports_paths() {
        let s = json!({"type": "object", "required": ["a"], "additionalProperties": false,
            "properties": {"a": {"type": "number", "minimum": 0}, "b": {"oneOf": [{"type": "string"}, {"type": "integer"}]}}});
        assert!(check(&s, &json!({"a": 1, "b": "x"})).is_ok());
        let e = check(&s, &json!({"a": -1, "c": 2})).unwrap_err();
        assert!(e.iter().any(|m| m.contains("$.a")) && e.iter().any(|m| m.contains("`c`")));
    }
}
