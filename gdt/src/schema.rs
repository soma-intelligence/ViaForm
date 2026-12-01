//! A small JSON Schema checker for command parameters: the subset the command schemas use
//! (`type`, `properties`, `required`, `additionalProperties: false`, `enum`, `minimum`,
//! `exclusiveMinimum`, `maximum`, `items`, `minItems`, `maxItems`, `oneOf` on `type` tags).
//! Each problem comes back with its path.

use serde_json::Value;

fn type_ok(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "number" => v.is_number(),
        "integer" => v.as_f64().is_some_and(|x| x.fract() == 0.0),
        "null" => v.is_null(),
        _ => true,
    }
}

/// Every problem of `value` against `schema`, as `path: message`.
pub fn check(schema: &Value, value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    walk(schema, value, "params", &mut out);
    out
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 40 { format!("{}...", &s[..s.char_indices().nth(37).map_or(s.len(), |(i, _)| i)]) } else { s }
}

fn walk(s: &Value, v: &Value, path: &str, out: &mut Vec<String>) {
    if let Some(t) = s.get("type") {
        let ok = match t {
            Value::String(t) => type_ok(t, v),
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).any(|t| type_ok(t, v)),
            _ => true,
        };
        if !ok {
            out.push(format!("{path}: expected {t}, got {}", short(v)));
            return;
        }
    }
    if let Some(options) = s.get("enum").and_then(Value::as_array)
        && !options.contains(v)
    {
        let list: Vec<String> = options.iter().map(|o| o.to_string()).collect();
        out.push(format!("{path}: {} is not one of {}", short(v), list.join(", ")));
    }
    if let Some(variants) = s.get("oneOf").and_then(Value::as_array) {
        // Tagged unions: pick the variant whose `type` const matches.
        let tag = v.get("type").and_then(Value::as_str);
        let chosen = variants
            .iter()
            .find(|var| var.pointer("/properties/type/const").and_then(Value::as_str) == tag && tag.is_some());
        match chosen {
            Some(var) => walk(var, v, path, out),
            None => {
                let tags: Vec<&str> = variants.iter().filter_map(|var| var.pointer("/properties/type/const").and_then(Value::as_str)).collect();
                out.push(format!("{path}.type: expected one of {}", tags.join(", ")));
            }
        }
    }
    if let Some(c) = s.get("const")
        && c != v
    {
        out.push(format!("{path}: expected {c}"));
    }
    if let Some(x) = v.as_f64() {
        if let Some(m) = s.get("minimum").and_then(Value::as_f64)
            && x < m
        {
            out.push(format!("{path}: {x} is below the minimum {m}"));
        }
        if let Some(m) = s.get("exclusiveMinimum").and_then(Value::as_f64)
            && x <= m
        {
            out.push(format!("{path}: {x} must be above {m}"));
        }
        if let Some(m) = s.get("maximum").and_then(Value::as_f64)
            && x > m
        {
            out.push(format!("{path}: {x} is above the maximum {m}"));
        }
    }
    if let Some(obj) = v.as_object() {
        let props = s.get("properties").and_then(Value::as_object);
        if let Some(req) = s.get("required").and_then(Value::as_array) {
            for r in req.iter().filter_map(Value::as_str) {
                if !obj.contains_key(r) {
                    out.push(format!("{path}.{r}: is required"));
                }
            }
        }
        for (k, val) in obj {
            match props.and_then(|p| p.get(k)) {
                Some(ps) => walk(ps, val, &format!("{path}.{k}"), out),
                None => {
                    if s.get("additionalProperties") == Some(&Value::Bool(false)) {
                        out.push(format!("{path}.{k}: unknown parameter"));
                    }
                }
            }
        }
    }
    if let Some(arr) = v.as_array() {
        if let Some(m) = s.get("minItems").and_then(Value::as_u64)
            && (arr.len() as u64) < m
        {
            out.push(format!("{path}: needs at least {m} items, got {}", arr.len()));
        }
        if let Some(m) = s.get("maxItems").and_then(Value::as_u64)
            && (arr.len() as u64) > m
        {
            out.push(format!("{path}: takes at most {m} items, got {}", arr.len()));
        }
        if let Some(items) = s.get("items") {
            for (i, it) in arr.iter().enumerate() {
                walk(items, it, &format!("{path}[{i}]"), out);
                if out.len() > 50 {
                    return;
                }
            }
        }
    }
}
