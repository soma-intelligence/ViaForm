//! Canonical JSON and fingerprints.
//!
//! Keys are sorted and no whitespace is written. Lengths are rounded to 1 um (3 decimals), a
//! number under a key ending in `_deg` to 0.01 degree (2 decimals). A float that is integral
//! after rounding is written as an integer, and `-0` as `0`. The fingerprint is the SHA-256
//! hex of the canonical bytes.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt::Write;

/// The canonical text of a JSON value.
pub fn canonical(v: &Value) -> String {
    let mut out = String::new();
    write_value(v, false, &mut out);
    out
}

/// SHA-256 hex (64 chars) of the canonical text.
pub fn fingerprint(v: &Value) -> String {
    sha_hex(canonical(v).as_bytes())
}

/// SHA-256 hex of raw bytes.
pub fn sha_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in digest {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn write_value(v: &Value, deg: bool, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                let _ = write!(out, "{i}");
            } else if let Some(u) = n.as_u64() {
                let _ = write!(out, "{u}");
            } else {
                write_float(n.as_f64().unwrap_or(0.0), deg, out);
            }
        }
        Value::String(s) => out.push_str(&serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(x, deg, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_else(|_| "\"\"".into()));
                out.push(':');
                write_value(&m[k], k.ends_with("_deg"), out);
            }
            out.push('}');
        }
    }
}

fn write_float(x: f64, deg: bool, out: &mut String) {
    let scale = if deg { 100.0 } else { 1000.0 };
    let r = (x * scale).round() / scale;
    if r == 0.0 {
        out.push('0');
    } else if r.fract() == 0.0 && r.abs() < 9.0e15 {
        let _ = write!(out, "{}", r as i64);
    } else {
        let _ = write!(out, "{r}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_sorts_keys_and_rounds_to_one_micron() {
        assert_eq!(canonical(&json!({"b": 1.00049, "a": [2, 0.0000004]})), r#"{"a":[2,0],"b":1}"#);
        assert_eq!(canonical(&json!({"rot_deg": 12.3456, "x": -0.0})), r#"{"rot_deg":12.35,"x":0}"#);
    }

    #[test]
    fn fractions_keep_their_shortest_form() {
        assert_eq!(canonical(&json!({"d": 3.2, "e": 0.125, "f": -1.5})), r#"{"d":3.2,"e":0.125,"f":-1.5}"#);
        assert_eq!(canonical(&json!({"s": "a\"b", "n": null, "t": true})), r#"{"n":null,"s":"a\"b","t":true}"#);
    }

    #[test]
    fn degrees_apply_inside_arrays_under_a_deg_key() {
        assert_eq!(canonical(&json!({"tilt_deg": [1.234, 2.0]})), r#"{"tilt_deg":[1.23,2]}"#);
    }

    #[test]
    fn sha_of_empty_input_is_the_known_digest() {
        assert_eq!(sha_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }
}
