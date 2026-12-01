//! A small JSON Schema checker for command parameters: the subset the command schemas use
//! (`type`, `properties`, `required`, `additionalProperties: false`, `enum`, `minimum`,
//! `exclusiveMinimum`, `maximum`, `items`, `minItems`, `maxItems`). Each problem comes back
//! with its path, so a front end can point at the field.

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
        if let Some(n) = s.get("minItems").and_then(Value::as_u64)
            && (arr.len() as u64) < n
        {
            out.push(format!("{path}: needs at least {n} items"));
        }
        if let Some(n) = s.get("maxItems").and_then(Value::as_u64)
            && (arr.len() as u64) > n
        {
            out.push(format!("{path}: holds at most {n} items"));
        }
        if let Some(items) = s.get("items") {
            for (i, x) in arr.iter().enumerate() {
                walk(items, x, &format!("{path}[{i}]"), out);
            }
        }
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 40 {
        format!("{}...", s.chars().take(37).collect::<String>())
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reports_every_problem_with_its_path() {
        let s = json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["check_id", "kind"],
            "properties": {
                "check_id": {"type": "string"},
                "kind": {"enum": ["plane", "cylinder"]},
                "tol": {"type": "number", "exclusiveMinimum": 0},
                "pts": {"type": "array", "items": {"type": "number"}, "maxItems": 2}
            }
        });
        let e = check(&s, &json!({"kind": "cone", "tol": 0, "pts": [1, "a", 3], "zzz": 1}));
        assert_eq!(e.len(), 6, "{e:?}");
        assert!(e.iter().any(|m| m.starts_with("params.check_id: is required")));
        assert!(check(&s, &json!({"check_id": "c", "kind": "plane"})).is_empty());
    }
}
